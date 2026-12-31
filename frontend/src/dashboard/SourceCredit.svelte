<script lang="ts">
  import type { Credit } from '../api/generated/types.gen';
  let { credit, dot=false }: {credit:Pick<Credit,'attribution'|'source'|'terms'>;dot?:boolean}=$props();
</script>
<a href={credit.source} rel="noreferrer" target="_blank">{credit.attribution}</a>{#if dot} · <a href={credit.terms} rel="noreferrer" target="_blank">Terms</a>{:else} (<a href={credit.terms} rel="noreferrer" target="_blank">terms</a>){/if}
