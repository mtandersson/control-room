<script lang="ts">
  import { loadLevel } from './price-scale';
  /** Unlike CapacityShareBar, this is a single 0–100% utilization track.
   * The caller prints the actual share and decides whether it is comparable. */
  let { share, element='span', decorative }: {share:number; element?:'span'|'div';decorative?:boolean}=$props();
</script>
<svelte:element this={element} class="track" aria-hidden={decorative}><i class={loadLevel(share)} style:width={`${Math.min(100,share)}%`}></i></svelte:element>
<style>
  .track { height:7px; border-radius:4px; background:var(--track); overflow:hidden; }
  .track i { display:block; height:7px; background:var(--accent); }
  .track i.warn { background:var(--map-warn); }
  .track i.full { background:var(--map-full); }
</style>
