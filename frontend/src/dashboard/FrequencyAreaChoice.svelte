<script lang="ts">
  import { gridAreas,gridName,type GridArea } from './frequency-model';
  let {area,onChoose}:{area:GridArea|null;onChoose:(area:GridArea)=>void}=$props();
</script>
<label>Overview synchronous grid
  <select aria-label="Overview synchronous grid" value={area??''} onchange={event=>{const next=gridAreas.find(id=>id===event.currentTarget.value);if(next)onChoose(next);}}>
    {#each gridAreas as id}<option value={id}>{gridName(id)}</option>{/each}
  </select>
</label>
<style>
  label { display:grid; gap:4px; color:var(--muted); font-size:11px; }
  select { min-height:44px; width:100%; min-width:0; font-size:12px; }
</style>
