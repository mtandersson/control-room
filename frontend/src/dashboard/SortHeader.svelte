<script lang="ts">
  let { label, unit, direction, sort, variant='connections' }: {
    label:string; unit?:string; direction?:'ascending'|'descending'|'none'; sort?:()=>void; variant?:'connections'|'explorer';
  } = $props();
  let icon = $derived(direction==='ascending'?'▴':direction==='descending'?'▾':'↕');
</script>
<th scope="col" aria-sort={direction}>
  {#if sort}
    <button type="button" class={variant==='connections'?'sort-header':'explorer-sort-header'} onclick={sort}>{label} <span aria-hidden={variant==='connections'?true:undefined}>{icon}</span>{#if unit}<small>{unit}</small>{/if}</button>
  {:else}{label}{#if unit}<small>{unit}</small>{/if}{/if}
</th>
<style>
  .sort-header { background:transparent; color:inherit; border:0; padding:2px; font:inherit; letter-spacing:inherit; text-transform:inherit; text-align:left; cursor:pointer; }
  .sort-header:hover, th[aria-sort] .sort-header span { color:var(--accent); }
  .sort-header:focus-visible { outline:2px solid var(--accent); }
  .explorer-sort-header { border:0; background:none; color:inherit; padding:5px 0; }
</style>
