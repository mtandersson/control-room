<script lang="ts">
  import { compactCreditName } from './source-display';
  import type { Credit } from '../api/generated/types.gen';
  let { credit, dot=false, short=false }: {credit:Pick<Credit,'attribution'|'source'|'terms'>;dot?:boolean;short?:boolean}=$props();
  let label=$derived(short?compactCreditName(credit):credit.attribution);
</script>
<a href={credit.source} rel="noreferrer" target="_blank" title={label!==credit.attribution?credit.attribution:undefined}>{label}</a>{#if dot} · <a href={credit.terms} rel="noreferrer" target="_blank">Terms</a>{:else} (<a href={credit.terms} rel="noreferrer" target="_blank">terms</a>){/if}
