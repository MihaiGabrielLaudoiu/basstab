/**
 * editor.js - editor manual de notas para alphaTab 1.9 (basstab).
 *
 * No modifica index.html: crea su propio panel y lo inserta en el host.
 * Solo usa la API publica de alphaTab.
 *
 * Uso:
 *   import { createEditor } from './editor.js';
 *   const editor = createEditor(api, document.getElementById('editorHost'));
 *
 * Requiere que la partitura este cargada (api.scoreLoaded). Activa
 * core.includeNoteBounds para poder seleccionar notas con el raton.
 */

import * as alphaTab from "./vendor/alphatab/alphaTab.min.mjs";

const DURATIONS = [
  [64, "1/64"],
  [32, "1/32"],
  [16, "1/16"],
  [8, "1/8"],
  [4, "1/4"],
  [2, "1/2"],
  [1, "1/1"],
];

const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

function durationLabel(value) {
  const found = DURATIONS.find((d) => d[0] === value);
  return found ? found[1] : `1/${value}`;
}

function noteLabel(note) {
  if (!note) return "Ninguna nota seleccionada";
  const beat = note.beat;
  const bar = beat && beat.voice && beat.voice.bar;
  const barNum = bar ? bar.index + 1 : "?";
  return `Compás ${barNum} · cuerda ${note.string} · traste ${note.fret} · duración ${durationLabel(beat.duration)}`;
}

function downloadText(filename, text) {
  const blob = new Blob([text], { type: "text/plain;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

function ensureNoteBounds(api) {
  const core = api.settings && api.settings.core;
  if (!core) return;
  if (core.includeNoteBounds === true) return;
  core.includeNoteBounds = true;
  if (typeof api.updateSettings === "function") {
    api.updateSettings();
  }
  if (typeof api.render === "function") {
    api.render();
  }
}

function css(el, styles) {
  Object.assign(el.style, styles);
}

function makeLabel(text) {
  const label = document.createElement("label");
  label.textContent = text;
  css(label, {
    display: "flex",
    flexDirection: "column",
    gap: "4px",
    fontSize: "12px",
    color: "#b7becc",
  });
  return label;
}

function makeInput(type) {
  const input = document.createElement("input");
  input.type = type;
  css(input, {
    font: "inherit",
    fontSize: "13px",
    color: "#e6e8ec",
    background: "#0c0e13",
    border: "1px solid #303744",
    borderRadius: "7px",
    padding: "8px 9px",
    width: "100%",
  });
  return input;
}

function makeButton(text, primary) {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.textContent = text;
  css(btn, {
    font: "inherit",
    fontSize: "13px",
    color: "#e6e8ec",
    background: primary ? "#2f6fed" : "#262b35",
    border: primary ? "1px solid #3f7ff0" : "1px solid #333a47",
    borderRadius: "7px",
    padding: "8px 13px",
    cursor: "pointer",
  });
  return btn;
}

/**
 * Crea el editor manual de notas.
 * @param {import('./vendor/alphatab/alphaTab.min.mjs').AlphaTabApi} api
 * @param {HTMLElement} [host]
 * @returns {{ element: HTMLElement, destroy: () => void, getSelectedNote: () => any }}
 */
export function createEditor(api, host = document.body) {
  const root = document.createElement("div");
  root.className = "note-editor";
  css(root, {
    display: "grid",
    gap: "10px",
    padding: "12px",
    borderTop: "1px solid #23262e",
    background: "#12151b",
    color: "#e6e8ec",
    font: "14px system-ui, sans-serif",
  });

  const title = document.createElement("div");
  title.textContent = "Editor de nota";
  css(title, {
    fontSize: "12px",
    textTransform: "uppercase",
    letterSpacing: ".07em",
    color: "#8b93a3",
  });

  const info = document.createElement("div");
  info.textContent = "Haz clic en una nota de la tablatura para seleccionarla.";
  css(info, { fontSize: "13px", color: "#c8cfdb", minHeight: "20px" });

  const status = document.createElement("div");
  status.setAttribute("aria-live", "polite");
  css(status, { fontSize: "12px", color: "#8b93a3", minHeight: "18px" });

  const form = document.createElement("div");
  css(form, {
    display: "grid",
    gridTemplateColumns: "repeat(auto-fit, minmax(120px, 1fr))",
    gap: "10px",
    alignItems: "end",
  });

  const stringLabel = makeLabel("Cuerda (1 = más aguda)");
  const stringInput = makeInput("number");
  stringInput.min = "1";
  stringInput.max = "8";
  stringInput.step = "1";
  stringInput.value = "1";
  stringLabel.appendChild(stringInput);

  const fretLabel = makeLabel("Traste (0-20)");
  const fretInput = makeInput("number");
  fretInput.min = "0";
  fretInput.max = "20";
  fretInput.step = "1";
  fretInput.value = "0";
  fretLabel.appendChild(fretInput);

  const durationLabelEl = makeLabel("Duración");
  const durationSelect = document.createElement("select");
  css(durationSelect, {
    font: "inherit",
    fontSize: "13px",
    color: "#e6e8ec",
    background: "#0c0e13",
    border: "1px solid #303744",
    borderRadius: "7px",
    padding: "8px 9px",
    width: "100%",
  });
  for (const [value, label] of DURATIONS) {
    const opt = document.createElement("option");
    opt.value = String(value);
    opt.textContent = label;
    durationSelect.appendChild(opt);
  }
  durationSelect.value = "8";
  durationLabelEl.appendChild(durationSelect);

  const actions = document.createElement("div");
  css(actions, { display: "flex", gap: "8px", flexWrap: "wrap", alignItems: "center" });

  const applyBtn = makeButton("Aplicar cambios", true);
  const exportBtn = makeButton("Exportar AlphaTex", false);
  const clearBtn = makeButton("Deseleccionar", false);
  applyBtn.disabled = true;
  clearBtn.disabled = true;

  actions.append(applyBtn, clearBtn, exportBtn);
  form.append(stringLabel, fretLabel, durationLabelEl);
  root.append(title, info, form, actions, status);
  host.appendChild(root);

  let selectedNote = null;

  function setStatus(text, isError) {
    status.textContent = text || "";
    status.style.color = isError ? "#ff7a7a" : "#8b93a3";
  }

  function syncFormFromNote(note) {
    if (!note) return;
    const stringCount = getStringCount();
    stringInput.max = String(stringCount);
    stringInput.value = String(clamp(Number(note.string) || 1, 1, stringCount));
    fretInput.value = String(clamp(Number(note.fret) || 0, 0, 20));
    const beat = note.beat;
    if (beat && beat.duration) {
      const dur = String(beat.duration);
      const has = Array.from(durationSelect.options).some((o) => o.value === dur);
      if (!has) {
        const opt = document.createElement("option");
        opt.value = dur;
        opt.textContent = durationLabel(beat.duration);
        durationSelect.appendChild(opt);
      }
      durationSelect.value = dur;
    }
  }

  function getStringCount() {
    const track = api.tracks && api.tracks[0];
    if (track && track.tuning && track.tuning.length > 0) {
      return track.tuning.length;
    }
    if (api.score && api.score.tracks && api.score.tracks[0] && api.score.tracks[0].tuning) {
      return api.score.tracks[0].tuning.length || 4;
    }
    return 4;
  }

  function selectNote(note) {
    selectedNote = note || null;
    if (!selectedNote) {
      info.textContent = "Haz clic en una nota de la tablatura para seleccionarla.";
      applyBtn.disabled = true;
      clearBtn.disabled = true;
      return;
    }
    applyBtn.disabled = false;
    clearBtn.disabled = false;
    syncFormFromNote(selectedNote);
    info.textContent = "Seleccionada: " + noteLabel(selectedNote);
    setStatus("Nota lista para editar.", false);
  }

  function validate() {
    const stringCount = getStringCount();
    const stringVal = Number(stringInput.value);
    const fretVal = Number(fretInput.value);
    const durationVal = Number(durationSelect.value);

    if (!Number.isInteger(stringVal) || stringVal < 1 || stringVal > stringCount) {
      return { ok: false, error: `La cuerda debe ser un entero entre 1 y ${stringCount}.` };
    }
    if (!Number.isInteger(fretVal) || fretVal < 0 || fretVal > 20) {
      return { ok: false, error: "El traste debe ser un entero entre 0 y 20." };
    }
    if (!Number.isFinite(durationVal) || durationVal <= 0) {
      return { ok: false, error: "La duración no es válida." };
    }
    return { ok: true, stringVal, fretVal, durationVal };
  }

  function applyChanges() {
    if (!selectedNote) {
      setStatus("No hay ninguna nota seleccionada.", true);
      return;
    }
    const check = validate();
    if (!check.ok) {
      setStatus(check.error, true);
      return;
    }

    const note = selectedNote;
    const beat = note.beat;
    note.string = check.stringVal;
    note.fret = check.fretVal;
    if (beat) {
      beat.duration = check.durationVal;
    }

    // alphaTab usa la cuerda como índice en algunos cálculos internos; el
    // modelo simple de nota es suficiente para re-renderizar la tablatura.
    api.render();
    syncFormFromNote(note);
    info.textContent = "Seleccionada: " + noteLabel(note);
    setStatus("Cambios aplicados y partitura actualizada.", false);
  }

  function exportAlphaTex() {
    const score = api.score;
    if (!score) {
      setStatus("No hay partitura cargada para exportar.", true);
      return;
    }
    try {
      const exporter = new alphaTab.exporter.AlphaTexExporter();
      // Firma en alphaTab 1.9: export(score, tracks?, settings?)
      const tracks = api.tracks && api.tracks.length > 0 ? api.tracks : score.tracks;
      const tex = exporter.export(score, tracks);
      if (typeof tex !== "string" || tex.length === 0) {
        setStatus("La exportación no produjo contenido AlphaTex.", true);
        return;
      }
      downloadText("basstab-editado.tex", tex);
      setStatus("AlphaTex exportado como basstab-editado.tex.", false);
    } catch (err) {
      console.error("Error exportando AlphaTex:", err);
      setStatus("No se pudo exportar AlphaTex: " + (err && err.message ? err.message : String(err)), true);
    }
  }

  function onNoteMouseDown(e) {
    const note = e && e.note;
    if (!note) return;
    selectNote(note);
  }

  function onScoreLoaded() {
    ensureNoteBounds(api);
    selectNote(null);
    const stringCount = getStringCount();
    stringInput.max = String(stringCount);
    setStatus("Partitura cargada. Selecciona una nota para editarla.", false);
  }

  function onKeyDown(event) {
    if (event.key === "Escape") {
      selectNote(null);
      setStatus("Selección cancelada.", false);
    }
  }

  applyBtn.addEventListener("click", applyChanges);
  clearBtn.addEventListener("click", () => {
    selectNote(null);
    setStatus("Selección cancelada.", false);
  });
  exportBtn.addEventListener("click", exportAlphaTex);
  root.addEventListener("keydown", onKeyDown);

  ensureNoteBounds(api);

  const offNote = api.noteMouseDown.on(onNoteMouseDown);
  const offScore = api.scoreLoaded.on(onScoreLoaded);

  // Si la partitura ya estaba cargada, sincronizar límites de cuerda.
  if (api.score) {
    onScoreLoaded();
  }

  return {
    element: root,
    destroy() {
      if (offNote && typeof offNote.off === "function") offNote.off();
      else if (typeof offNote === "function") offNote();
      if (offScore && typeof offScore.off === "function") offScore.off();
      else if (typeof offScore === "function") offScore();
      applyBtn.removeEventListener("click", applyChanges);
      exportBtn.removeEventListener("click", exportAlphaTex);
      root.removeEventListener("keydown", onKeyDown);
      root.remove();
    },
    getSelectedNote() {
      return selectedNote;
    },
  };
}
