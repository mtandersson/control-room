<script lang="ts">
  let { bins, variant, missing }: {
    bins:readonly {label:string;color:string}[];variant:'map'|'wall'|'area'|'mix';missing?:string;
  }=$props();
  const classes={map:'scale map-scale',wall:'scale wall-scale',area:'chart-scale',mix:'legend mix-legend'};
</script>
<svelte:element this={variant==='area'?'p':'div'} class={classes[variant]}>
  {#if variant==='area'}€/MWh {/if}{#each bins as bin (bin.label)}<span class={variant==='area'?'key':undefined}><i style:background={bin.color}></i>{bin.label}</span>{/each}{#if missing}<span><i style:background={missing}></i>no price</span>{/if}
</svelte:element>
<style>
  .map-scale { display:flex; flex-wrap:wrap; margin-top:5px; }
  .map-scale span { flex:1; min-width:52px; text-align:center; }
  .map-scale i,.wall-scale i { display:block; height:10px; margin-bottom:3px; }
  .wall-scale { display:flex; font-size:10.5px; text-align:center; color:var(--muted); }
  .wall-scale span { flex:1; }
  .chart-scale { display:flex; flex-wrap:wrap; gap:10px; font-size:11px; color:var(--muted); margin:8px 0 0; }
  .key { display:inline-flex; align-items:center; gap:5px; }
  .key i { width:18px; height:10px; border-radius:2px; }
  .mix-legend { display:flex; flex-wrap:wrap; gap:4px 16px; font-size:12px; margin:8px 0; }
  .mix-legend i { display:inline-block; width:11px; height:11px; border-radius:3px; margin-right:6px; vertical-align:-1px; }
  @media (max-width:680px) { .map-scale { flex-wrap:nowrap; } .map-scale span { min-width:0; font-size:10px; } }
</style>
