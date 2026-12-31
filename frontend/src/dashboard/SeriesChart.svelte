<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Reading } from './model';
  import PriceChart from './PriceChart.svelte';
  import PriceTable from './PriceTable.svelte';
  let { readings, from, to, reference, referenceLabel, colorFor, ink, height, zeroLine, provider, name, unit, periodLabel, between }: {
    readings:Reading[]; from:string; to:string; reference:string; referenceLabel?:string; colorFor?:(value:number)=>string;
    ink?:{axis:string;grid:string}; height?:number; zeroLine?:boolean; provider:(id:string)=>string; name?:string; unit?:string; periodLabel?:string;
    /** A view can keep its own explanatory notice between chart and table. */
    between?:Snippet;
  } = $props();
</script>
<PriceChart {readings} {from} {to} {reference} {referenceLabel} {colorFor} {ink} {height} {zeroLine}/>
{@render between?.()}
<PriceTable {readings} {from} {to} {provider} {name} {unit} {periodLabel}/>
