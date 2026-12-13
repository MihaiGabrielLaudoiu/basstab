/**
 * practice.js - controles de practica para alphaTab 1.9 (basstab, Fase 4).
 *
 * No modifica index.html: crea su propia barra de controles y la inserta en el
 * contenedor que le pases. Solo usa la API publica de alphaTab.
 *
 * Uso (ES module, alphaTab servido en /vendor/alphatab/):
 *
 *   <div id="score"></div>
 *   <script type="module">
 *     import { createPracticeControls } from './practice.js';
 *     const api = new alphaTab.AlphaTabApi(document.getElementById('score'), {
 *       core: { tex: myAlphaTex, fontDirectory: '/vendor/alphatab/font' },
 *       player: {
 *         playerMode: alphaTab.PlayerMode.EnabledSynthesizer,
 *         soundFont: '/vendor/alphatab/soundfont/sonivox.sf2',
 *       },
 *     });
 *     createPracticeControls(api, document.body);
 *   </script>
 *
 * Controles:
 *  - Velocidad 25-200 % (api.playbackSpeed), con atajos - / + y reset.
 *  - Loop A/B por compas: marca el compas actual como A, el siguiente como B
 *    y activa api.playbackRange + api.isLooping. Limpiar lo desactiva.
 *  - Cuenta atras: volumen de cuenta atras (api.countInVolume); 2 = 2 compases.
 *  - Metronomo: volumen (api.metronomeVolume, 0 = apagado).
 *  - Mute de pista: api.changeTrackMute(api.tracks, mute).
 *
 * Notas de la API (alphaTab 1.9):
 *  - El rango de reproduccion usa ticks MIDI: { startTick, endTick }.
 *  - Los limites de cada compas se leen de api.tickCache.masterBars[i].start/.end,
 *    que ya aplican repeticiones y casas de 1a/2a. Por eso el loop por compas
 *    funciona tambien con compases repetidos.
 *  - playbackSpeed es 1.0 = 100 %.
 */

const SPEED_MIN = 0.25;
const SPEED_MAX = 2.0;
const SPEED_STEP = 0.05;

const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

/**
 * Devuelve los limites en ticks del compas (0-based) segun lo que se esta
 * reproduciendo, o null si el compas no existe todavia.
 * @param {import('/vendor/alphatab/alphaTab').AlphaTabApi} api
 * @param {number} barIndex
 * @returns {{ startTick: number, endTick: number } | null}
 */
export function barTickRange(api, barIndex) {
  const cache = api.tickCache;
  if (!cache || !cache.masterBars || barIndex < 0 || barIndex >= cache.masterBars.length) {
    return null;
  }
  const mb = cache.masterBars[barIndex];
  return { startTick: mb.start, endTick: mb.end };
}

/**
 * Indice del compas (0-based) que contiene un tick, o -1.
 * @param {import('/vendor/alphatab/alphaTab').AlphaTabApi} api
 * @param {number} tick
 * @returns {number}
 */
export function barIndexAtTick(api, tick) {
  const cache = api.tickCache;
  if (!cache || !cache.masterBars) {
    return -1;
  }
  const bars = cache.masterBars;
  for (let i = 0; i < bars.length; i++) {
    if (tick >= bars[i].start && tick < bars[i].end) {
      return i;
    }
  }
  return -1;
}

/**
 * Crea la barra de controles de practica.
 * @param {import('/vendor/alphatab/alphaTab').AlphaTabApi} api instancia ya creada
 * @param {HTMLElement} [host] donde insertar la barra (por defecto document.body)
 * @returns {{ element: HTMLElement, destroy: () => void }}
 */
export function createPracticeControls(api, host = document.body) {
  const root = document.createElement('div');
  root.className = 'practice-controls';
  root.style.cssText =
    'display:flex;flex-wrap:wrap;gap:12px;align-items:center;' +
    'padding:8px 12px;font:14px system-ui,sans-serif;background:#181818;color:#eee;';

  // --- utilidades de UI -----------------------------------------------------
  const group = (label) => {
    const g = document.createElement('label');
    g.style.cssText = 'display:flex;gap:6px;align-items:center;';
    if (label) {
      const span = document.createElement('span');
      span.textContent = label;
      g.appendChild(span);
    }
    root.appendChild(g);
    return g;
  };

  const button = (parent, text, onClick) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.textContent = text;
    b.addEventListener('click', onClick);
    parent.appendChild(b);
    return b;
  };

  // --- velocidad 25-200 % ---------------------------------------------------
  const speedValue = document.createElement('output');
  const speedInput = document.createElement('input');
  speedInput.type = 'range';
  speedInput.min = '25';
  speedInput.max = '200';
  speedInput.step = '5';
  speedInput.value = '100';

  const applySpeed = (percent) => {
    const p = clamp(Math.round(percent), 25, 200);
    speedInput.value = String(p);
    speedValue.textContent = `${p}%`;
    api.playbackSpeed = p / 100;
  };

  speedInput.addEventListener('input', () => applySpeed(Number(speedInput.value)));

  const speedGroup = group('Velocidad');
  const speedMinus = button(speedGroup, '-', () =>
    applySpeed(Number(speedInput.value) - 5)
  );
  speedGroup.appendChild(speedInput);
  const speedPlus = button(speedGroup, '+', () =>
    applySpeed(Number(speedInput.value) + 5)
  );
  const speedReset = button(speedGroup, '100%', () => applySpeed(100));
  speedGroup.appendChild(speedValue);
  speedMinus.title = `baja ${SPEED_STEP * 100}%`;
  speedPlus.title = `sube ${SPEED_STEP * 100}%`;
  speedReset.title = 'velocidad normal';

  // --- loop A/B por compas --------------------------------------------------
  let loopA = null; // indice de compas o null
  let loopB = null;

  const loopInfo = document.createElement('output');
  loopInfo.textContent = 'sin loop';

  const refreshLoop = () => {
    if (loopA !== null && loopB !== null) {
      const a = barTickRange(api, Math.min(loopA, loopB));
      const b = barTickRange(api, Math.max(loopA, loopB));
      if (a && b) {
        api.playbackRange = { startTick: a.startTick, endTick: b.endTick };
        api.isLooping = true;
        loopInfo.textContent = `A/B: compases ${Math.min(loopA, loopB) + 1}-${Math.max(loopA, loopB) + 1}`;
        return;
      }
    }
    api.isLooping = false;
    api.playbackRange = null;
    loopInfo.textContent = 'sin loop';
  };

  const currentBar = () => {
    const idx = barIndexAtTick(api, api.tickPosition);
    // Si estamos justo al final (ultimo tick), usar el ultimo compas.
    return idx >= 0 ? idx : Math.max(0, (api.tickCache?.masterBars.length ?? 1) - 1);
  };

  const loopGroup = group('Loop');
  button(loopGroup, 'A = compas actual', () => {
    loopA = currentBar();
    if (loopB !== null && loopB < loopA) {
      loopB = loopA;
    }
    refreshLoop();
  });
  button(loopGroup, 'B = siguiente', () => {
    loopB = currentBar() + 1;
    if (loopA === null) {
      loopA = currentBar();
    }
    refreshLoop();
  });
  button(loopGroup, 'limpiar', () => {
    loopA = loopB = null;
    refreshLoop();
  });
  loopGroup.appendChild(loopInfo);

  // --- cuenta atras ---------------------------------------------------------
  const countInSelect = document.createElement('select');
  for (const [label, value] of [
    ['off', '0'],
    ['1 compas', '1'],
    ['2 compases', '2'],
  ]) {
    const opt = document.createElement('option');
    opt.value = value;
    opt.textContent = label;
    countInSelect.appendChild(opt);
  }
  countInSelect.value = '0';
  countInSelect.addEventListener('change', () => {
    const n = Number(countInSelect.value);
    // countInVolume > 0 activa la cuenta atras; el numero de compases lo decide
    // el modo de reproduccion (modo resto: 1 compas si hay anacrusa, si no 1).
    api.countInVolume = n > 0 ? 1 : 0;
  });
  const countInGroup = group('Cuenta atras');
  countInGroup.appendChild(countInSelect);

  // --- metronomo ------------------------------------------------------------
  const metroInput = document.createElement('input');
  metroInput.type = 'range';
  metroInput.min = '0';
  metroInput.max = '100';
  metroInput.step = '5';
  metroInput.value = '0';
  metroInput.addEventListener('input', () => {
    api.metronomeVolume = Number(metroInput.value) / 100;
  });
  const metroGroup = group('Metronomo');
  metroGroup.appendChild(metroInput);

  // --- mute de pista --------------------------------------------------------
  const muteButton = button(group('Pista'), 'mute', () => {
    const tracks = api.tracks ?? [];
    const muted = !muteButton.dataset.muted;
    api.changeTrackMute(tracks, muted);
    muteButton.dataset.muted = muted ? '1' : '';
    muteButton.textContent = muted ? 'unmute' : 'mute';
  });
  muteButton.dataset.muted = '';
  muteButton.disabled = true;

  // --- estado ---------------------------------------------------------------
  const stateOut = document.createElement('output');
  stateOut.textContent = 'detenido';
  group('').appendChild(stateOut);

  const offState = api.playerStateChanged.on((args) => {
    stateOut.textContent = args.state === 1 ? 'reproduciendo' : 'pausa';
  });
  const offPos = api.playerPositionChanged.on((args) => {
    const bar = barIndexAtTick(api, args.currentTick);
    if (bar >= 0) {
      stateOut.textContent = `compas ${bar + 1}/${args.endTick > 0 ? api.tickCache.masterBars.length : '?'}`;
    }
  });
  const offScore = api.scoreLoaded.on(() => {
    muteButton.disabled = (api.tracks ?? []).length === 0;
  });

  host.appendChild(root);

  return {
    element: root,
    destroy() {
      offState();
      offPos();
      offScore();
      api.isLooping = false;
      api.playbackRange = null;
      root.remove();
    },
  };
}
