<script lang="ts">
  import { relativeTime } from './relative-time';

  let { hoursBack, keptHours, absolute, onChange, onCommit }: {
    hoursBack: number; keptHours: number; absolute: string; onChange: (hours: number) => void; onCommit:()=>void;
  } = $props();
  const THUMB = 18;
  // The thumb centre traverses the input width minus one thumb diameter.
  // Keep the visual label aligned with the actual native range at both ends.
  let hours = $derived(Math.min(keptHours, Math.max(0, hoursBack)));
  let fraction = $derived(1 - hours / keptHours);
  let thumbCentre = $derived(`calc(${fraction * 100}% + ${THUMB * (.5 - fraction)}px)`);
  let label = $derived(hours===0&&absolute!=='Now'?{compact:'Selected',spoken:'Selected time'}:relativeTime(hours));
  let pointer = $state<number | null>(null);
  let hovering = $state(false);
  let keyboard = $state(false);

  function finish(event: PointerEvent) {
    if (event.pointerId === pointer) pointer = null;
  }
</script>

<svelte:window onpointerup={finish} onpointercancel={finish} onblur={() => { pointer = null; hovering = false; keyboard = false; }}/>
<div class={["time-scrubber", pointer !== null && "dragging", hovering && "hovering", keyboard && "keyboard"]} style:--thumb-size={`${THUMB}px`} style:--progress={`${fraction * 100}%`}>
  <input type="range" min={-keptHours} max="0" step="1" value={-hours} aria-label="Hours back in time"
    aria-valuetext={absolute === 'Now' ? label.spoken : `${label.spoken}, ${absolute}`}
    onchange={onCommit}
    oninput={event => onChange(-Number(event.currentTarget.value))}
    onpointerenter={event => hovering = event.pointerType === 'mouse' || event.pointerType === 'pen'}
    onpointerleave={() => hovering = false}
    onfocus={event => keyboard = pointer === null && event.currentTarget.matches(':focus-visible')}
    onkeydown={() => keyboard = true}
    onblur={() => keyboard = false}
    onpointerdown={event => {
      if (event.isPrimary && event.button === 0) {
        pointer = event.pointerId; keyboard = false;
        if (event.pointerType === 'touch') hovering = false;
      }
    }}
    onlostpointercapture={finish}/>
  <span class="time-tooltip" aria-hidden="true" style:left={thumbCentre}>{label.compact}</span>
</div>

<style>
  .time-scrubber { flex: 1; min-width: 80px; position: relative;
    --range-track: linear-gradient(to right, var(--accent) 0%, var(--accent) var(--progress), var(--track) var(--progress), var(--track) 100%); }
  /* An explicit thumb diameter lets the label use the native range geometry
     instead of guessing browser-specific default thumb widths. */
  input { appearance: none; display: block; width: 100%; height: 36px; margin: 0; background: transparent; cursor: pointer; touch-action: pan-y; }
  input::-webkit-slider-runnable-track { height: 6px; border-radius: 999px; background: var(--range-track); border: 1px solid var(--line); }
  input::-moz-range-track { height: 6px; border-radius: 999px; background: var(--range-track); border: 1px solid var(--line); }
  input::-webkit-slider-thumb { appearance: none; width: var(--thumb-size); height: var(--thumb-size); margin-top: -7px; border-radius: 50%; border: 1px solid var(--line); background: var(--accent); }
  input::-moz-range-thumb { box-sizing: border-box; width: var(--thumb-size); height: var(--thumb-size); border-radius: 50%; border: 1px solid var(--line); background: var(--accent); }
  .time-tooltip { position: absolute; z-index: 6; bottom: 32px; transform: translateX(-50%); visibility: hidden; pointer-events: none; white-space: nowrap;
    color: var(--map-ink); background: var(--card); border: 1px solid var(--line); border-radius: 6px; box-shadow: 0 3px 10px #0003;
    padding: 3px 7px; font-size: 13px; font-weight: 650; line-height: 1.15; font-variant-numeric: tabular-nums; }
  .time-tooltip::after { content: ''; position: absolute; left: 50%; top: 100%; transform: translate(-50%, -2px) rotate(45deg); width: 6px; height: 6px;
    background: var(--card); border-right: 1px solid var(--line); border-bottom: 1px solid var(--line); }
  .dragging .time-tooltip, .hovering .time-tooltip, .keyboard .time-tooltip { visibility: visible; }
  /* Use the top of the 44px touch target for the floating label on phones,
     with the native track slightly lower. The tooltip fits above the thumb
     without a separate empty row or covering the selected timestamp. */
  @media (max-width: 680px) {
    input { height: 44px; padding: 10px 0 0; }
    .time-tooltip { bottom: 26px; padding: 2px 6px; font-size: 12px; line-height: 1; }
  }
  @media (forced-colors: active) {
    input::-webkit-slider-runnable-track { forced-color-adjust: none; background: CanvasText; }
    input::-moz-range-track { forced-color-adjust: none; background: CanvasText; }
    input::-webkit-slider-thumb { forced-color-adjust: none; background: Highlight; }
    input::-moz-range-thumb { forced-color-adjust: none; background: Highlight; }
  }
</style>
