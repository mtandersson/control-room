<script lang="ts">
  import type { ScaleMode } from './price-scale';
  let { mode, onchoose }: { mode: ScaleMode; onchoose: (mode: ScaleMode) => void } = $props();
</script>
<div class="scale-choice" role="group" aria-label="Price colour scale">
  <span>Colours</span>
  <button type="button" aria-pressed={mode === 'relative'} title="Compared with the other prices shown" onclick={() => onchoose('relative')}>Relative</button>
  <button type="button" aria-pressed={mode === 'fixed'} title="The same price always has the same colour" onclick={() => onchoose('fixed')}>Fixed</button>
</div>
<style>
  .scale-choice { display: flex; align-items: center; gap: 4px; font-size: 11px; }
  span { color: var(--muted); margin-right: 2px; }
  button { font-size: 11px; min-height: 28px; padding: 3px 9px; }
  button[aria-pressed=true] { border-color: currentColor; font-weight: 700; }
</style>
