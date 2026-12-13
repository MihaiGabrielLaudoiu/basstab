#!/bin/bash
# demucs-on-demand.sh <wav> [outdir]
# Ejecuta demucs solo bajo demanda: un trabajo a la vez (flock),
# cache por hash del wav, y no deja procesos demucs al terminar.
# Salida: bass.wav en outdir (por defecto, junto al wav).
set -u

WAV=${1:-}
OUTDIR=${2:-}

if [ -z "$WAV" ]; then
  echo "uso: demucs-on-demand.sh <wav> [outdir]" >&2
  exit 2
fi

if [ ! -f "$WAV" ]; then
  echo "demucs-on-demand: wav no existe: $WAV" >&2
  exit 2
fi

case "$WAV" in
  /*) ;;
  *) WAV="$PWD/$WAV" ;;
esac

OUTDIR=${OUTDIR:-$(dirname "$WAV")}
mkdir -p "$OUTDIR" || exit 2

CACHE=${XDG_CACHE_HOME:-$HOME/.cache}/basstab-separate
mkdir -p "$CACHE" || exit 2
LOCK="$CACHE/.lock"

exec 9>"$LOCK"
flock 9 || exit 2

HASH=$(sha256sum "$WAV" | cut -d' ' -f1)
if [ -z "$HASH" ]; then
  echo "demucs-on-demand: no se pudo hashear $WAV" >&2
  exit 2
fi

CACHEDIR="$CACHE/$HASH"
if [ -f "$CACHEDIR/bass.wav" ]; then
  cp "$CACHEDIR/bass.wav" "$OUTDIR/bass.wav"
  exit 0
fi

WORK=$(mktemp -d) || exit 2

DEMUCS=${DEMUCS:-$(command -v demucs || true)}
if [ -z "$DEMUCS" ]; then
  DEMUCS="$(cd "$(dirname "$0")/.." && pwd)/.venv/bin/demucs"
fi
NAME=$(basename "$WAV")
NAME=${NAME%.*}

setsid bash -c 'exec nice -n 19 "$1" -n htdemucs --two-stems=bass -d cpu -o "$2" "$3"' _ "$DEMUCS" "$WORK" "$WAV" &
DEMPID=$!
wait "$DEMPID"
STATUS=$?
kill -- -"$DEMPID" 2>/dev/null

if [ "$STATUS" -ne 0 ]; then
  echo "demucs-on-demand: demucs falló (status $STATUS)" >&2
  rm -rf "$WORK"
  exit "$STATUS"
fi

BASS="$WORK/htdemucs/$NAME/bass.wav"
if [ ! -f "$BASS" ]; then
  echo "demucs-on-demand: no se encontró $BASS" >&2
  rm -rf "$WORK"
  exit 1
fi

mkdir -p "$CACHEDIR"
cp "$BASS" "$CACHEDIR/bass.wav"
cp "$CACHEDIR/bass.wav" "$OUTDIR/bass.wav"
rm -rf "$WORK"
exit 0
