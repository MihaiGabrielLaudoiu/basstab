#!/bin/bash
# validate.sh - validacion con tabs reales de bigbasstabs.
#
# Para cada cancion: baja 60-90 s de audio de YouTube (yt-dlp), separa el
# bajo con demucs (un trabajo a la vez) y compara la secuencia de notas del
# pipeline con la secuencia de la tab (LCS exacto / pitch-class / +-1).
# Escribe docs/VALIDATION.md con la tabla y un diagnostico automatico.
set -u
export LC_ALL=C

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 2

JSONL=${TAB_JSONL:-$HOME/Projects/basstab/work/scraped/bigbasstabs.jsonl}
CACHE=${CACHE:-work/cache/validate}
BIN=${BIN:-target/release/basstab}
SONG_SECS=${SONG_SECS:-90}
LEVEL=${LEVEL:-hard}
OUT_DOC=${OUT_DOC:-docs/VALIDATION.md}
DEMUCS_ON_DEMAND=$ROOT/scripts/demucs-on-demand.sh

YTDLP=${YTDLP:-$ROOT/.venv/bin/yt-dlp}
if [ ! -x "$YTDLP" ]; then
  YTDLP=$(command -v yt-dlp || true)
fi
if [ -z "$YTDLP" ]; then
  echo "validate: falta yt-dlp" >&2
  exit 2
fi

if [ -z "${DEMUCS:-}" ]; then
  for cand in "$ROOT/.venv/bin/demucs" "$HOME/Projects/basstab/.venv/bin/demucs"; do
    if [ -x "$cand" ]; then
      DEMUCS=$cand
      break
    fi
  done
fi
if [ -z "${DEMUCS:-}" ]; then
  DEMUCS=$(command -v demucs || true)
fi
if [ -z "${DEMUCS:-}" ]; then
  echo "validate: falta demucs" >&2
  exit 2
fi
export DEMUCS

if [ ! -f "$JSONL" ]; then
  echo "validate: no existe $JSONL (usa: basstab scrape bigbasstabs --max 60)" >&2
  exit 2
fi
if [ ! -x "$BIN" ]; then
  echo "validate: compilando $BIN" >&2
  cargo build --release || exit 2
fi

mkdir -p "$CACHE" docs || exit 2
ROWS=$(mktemp) || exit 2
trap 'rm -f "$ROWS"' EXIT

# indice en el JSONL: por artista+titulo si hay jq, si no el indice fijo.
find_index() {
  local artist=$1 key=$2 fallback=$3 idx=""
  if command -v jq >/dev/null 2>&1; then
    idx=$(jq -r --arg a "$artist" --arg t "$key" '
      select(.artist==$a and (.title|ascii_downcase|contains($t|ascii_downcase)))
      | input_line_number-1' "$JSONL" 2>/dev/null | head -1)
  fi
  if [ -n "$idx" ]; then
    echo "$idx"
  else
    echo "$fallback"
  fi
}

# Canciones reconocibles de 4 cuerdas presentes en el jsonl del scraper.
# indice fijo de respaldo (scrape --max 60 sobre bigbasstabs).
NAMES=(
  "Metallica|The Unforgiven|Metallica The Unforgiven|40"
  "Red Hot Chili Peppers|Dani California|Red Hot Chili Peppers Dani California|35"
  "Duran Duran|Cracks in the pavement|Duran Duran Cracks in the Pavement|57"
  "Cutting Crew|Died in Your Arms|Cutting Crew I Just Died In Your Arms|51"
)

fetch_audio() {
  local slug=$1 query=$2 wav=$3 full
  full=$CACHE/$slug.full.wav
  if [ -s "$wav" ]; then
    return 0
  fi
  echo "  bajando audio: $query" >&2
  nice -n 19 "$YTDLP" -f "bestaudio/best" -x --audio-format wav \
    --postprocessor-args "-ar 44100" -o "$CACHE/$slug.full.%(ext)s" \
    "ytsearch1:$query" >"$CACHE/$slug.ytdlp.log" 2>&1 || return 1
  if [ ! -f "$full" ]; then
    return 1
  fi
  ffmpeg -y -t "$SONG_SECS" -i "$full" -ar 44100 "$wav" >/dev/null 2>&1 || return 1
  rm -f "$full"
  return 0
}

printf 'Validacion con tabs reales — %s\n\n' "$(date -u +%F)" >"$OUT_DOC"
printf 'Audio de YouTube (primeros %s s) separado con htdemucs; tab de `bigbasstabs.jsonl`.\n\n' "$SONG_SECS" >>"$OUT_DOC"
printf '| Cancion | notas tab | notas pipeline | LCS exacto | pitch-class | ±1 semitono | offset | LCS transpuesto |\n' >>"$OUT_DOC"
printf '|---|---:|---:|---:|---:|---:|---:|---:|\n' >>"$OUT_DOC"

n_ok=0
for spec in "${NAMES[@]}"; do
  IFS='|' read -r artist title query fallback <<<"$spec"
  echo "== $artist - $title" >&2
  idx=$(find_index "$artist" "$title" "$fallback")
  slug=$(printf '%s_%s' "$artist" "$title" | tr 'A-Z' 'a-z' | tr -cs 'a-z0-9' '_' | cut -c1-60)
  wav=$CACHE/$slug.wav

  status=ok
  if ! fetch_audio "$slug" "$query" "$wav"; then
    status="sin audio"
  fi
  if [ "$status" = ok ]; then
    sepdir=$CACHE/$slug
    mkdir -p "$sepdir"
    if ! nice -n 19 "$DEMUCS_ON_DEMAND" "$wav" "$sepdir" >>"$CACHE/$slug.demucs.log" 2>&1; then
      status="sin separacion"
    fi
  fi
  if [ ! -f "$CACHE/$slug/bass.wav" ]; then
    status=${status/#ok/sin bajo}
  fi

  if [ "$status" = ok ]; then
    line=$(nice -n 19 "$BIN" validate "$CACHE/$slug/bass.wav" \
      --tab-jsonl "$JSONL" --index "$idx" --level "$LEVEL" --tsv 2>"$CACHE/$slug.validate.log")
    if [ -z "$line" ]; then
      status="validate fallo"
    else
      printf '%s\n' "$line" >>"$ROWS"
      n_ok=$((n_ok + 1))
    fi
  fi
  if [ "$status" != ok ]; then
    printf '%s\t%s\tERROR: %s\n' "$artist" "$title" "$status" >&2
    printf '| %s — %s | - | - | - | - | - | - | - |\n' "$artist" "$title" >>"$OUT_DOC"
  fi
done

# Tabla y diagnostico a partir de las filas TSV.
while IFS=$'\t' read -r artist title nref nest ex pc semi off tr cover oct; do
  if [ "$off" -gt 0 ]; then
    offstr="+$off"
  else
    offstr=$off
  fi
  printf '| %s — %s | %s | %s | %.3f | %.3f | %.3f | %s | %.3f |\n' \
    "$artist" "$title" "$nref" "$nest" "$ex" "$pc" "$semi" "$offstr" "$tr" >>"$OUT_DOC"
done <"$ROWS"

{
  printf '\n## Diagnostico por cancion\n\n'
  while IFS=$'\t' read -r artist title nref nest ex pc semi off tr cover oct; do
    diag=$(printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
      "$nref" "$nest" "$ex" "$pc" "$semi" "$off" "$tr" "$oct" | awk -F'\t' '{
        nref=$1; nest=$2; ex=$3; pc=$4; semi=$5; off=$6; tr=$7; oct=$8;
        parts="";
        if (nest+0 == 0) { print "el pipeline no detecto notas (audio vacio o separacion fallida)"; next }
        if (off+0 == 0) parts=parts "sin transposicion global; ";
        else if (off%12 == 0) parts=parts sprintf("offset %+d (multiplo de 12: probable salto de octava); ", off);
        else parts=parts sprintf("offset %+d semitonos (afinacion distinta o tab en otra tonalidad); ", off);
        if (pc-ex > 0.05) parts=parts "pitch-class sube al plegar octava; ";
        if (semi-pc > 0.05) parts=parts "±1 semitono mejora: errores de semitono/afinacion; ";
        if (nest < 20) parts=parts "el detector apenas produce notas en 90 s; ";
        if (ex < 0.2) parts=parts "baja cobertura LCS/n_est: notas detectadas que no siguen la tab (fantasma o desalineadas); ";
        if (ex < 0.15) parts=parts "secuencia global poco reconocible (ritmo/estructura o tab parcial); ";
        if (oct+0 > 0.25) parts=parts sprintf("%.0f%% de diferencias en octavas; ", oct*100);
        if (parts == "") parts="buena coincidencia de secuencia";
        print substr(parts, 1, length(parts)-2);
      }')
    cover_pct=$(awk -v c="$cover" 'BEGIN { printf "%.1f", c*100 }')
    printf -- '- **%s — %s** (tab %s, pipeline %s, cubre %s%% de la tab, LCS exacto): %s\n' \
      "$artist" "$title" "$nref" "$nest" "$cover_pct" "$diag"
  done <"$ROWS"
  if [ "$n_ok" -eq 0 ]; then
    printf -- '- sin canciones validadas (revisa red, yt-dlp y demucs)\n'
  fi
} >>"$OUT_DOC"

{
  printf '\n## Metodo\n\n'
  printf -- '- Tab: `src/scrape.rs` (JSONL) y `src/tabparse.rs` (guiones `—` normalizados).\n'
  printf -- '- Audio: `yt-dlp` (primeros %s s, cache en `%s`), separacion con `scripts/demucs-on-demand.sh` (htdemucs, un trabajo a la vez, nice).\n' "$SONG_SECS" "$CACHE"
  printf -- '- Comparacion: LCS sobre secuencias MIDI (sin tiempos, la tab no los trae), nivel `%s` para medir transcripcion sin que la simplificacion por dificultad borre notas.\n' "$LEVEL"
  printf -- '- Similitud: `LCS/n_est` (fraccion de la secuencia detectada que aparece, en orden, en la tab). La tab cubre la cancion completa y el audio solo %s s, asi que normalizar por el total de la tab diluiria la medida; la columna tab/pipeline muestra `n_ref/n_est`.\n' "$SONG_SECS"
  printf -- '- Offset: moda del histograma de diferencias `pipeline - tab`; "transpuesto" aplica ese offset antes del LCS exacto.\n'
  printf -- '- Diagnostico: octava si el offset es multiplo de 12; afinacion si mejora al plegar pitch-class o tolerar ±1; notas fantasma/desalineadas si la cobertura LCS/n_est es baja; el ritmo no se puntua porque la tab no trae tiempos (solo se evalua la secuencia).\n'
} >>"$OUT_DOC"

echo "ok: $n_ok canciones -> $OUT_DOC" >&2
