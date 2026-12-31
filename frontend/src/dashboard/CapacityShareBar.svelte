<script lang="ts">
  import type { Direction } from './connection-capacity';
  let { direction, width }: { direction: Direction; width: number } = $props();
</script>

<!-- The row spells out the direction, MW and percentage; this is decorative. -->
<span class="capacity-track" aria-hidden="true" data-direction={direction}>
  {#if width > 0 && (direction === 'import' || direction === 'export')}
    <i class={direction} style:width={`${width}%`}></i>
  {/if}
</span>

<style>
  .capacity-track { position: relative; display: block; height: 7px; border-radius: 4px; background: var(--track); overflow: hidden; }
  .capacity-track::after { content: ''; position: absolute; top: 0; bottom: 0; left: 50%; width: 1px; background: var(--muted); transform: translateX(-50%); }
  i { position: absolute; top: 0; bottom: 0; }
  i.import { right: 50%; background: var(--map-full); }
  i.export { left: 50%; background: var(--map-positive, var(--accent)); }
</style>
