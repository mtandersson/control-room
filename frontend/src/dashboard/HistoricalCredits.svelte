<script lang="ts">
  import type { Credit } from '../api/generated/types.gen';
  import { fromNed } from './live-power';
  import NedCredit from './NedCredit.svelte';
  let { sources, label = 'Sources', compact = false }: {sources:Credit[];label?:string;compact?:boolean} = $props();
</script>
{#if sources.length}
  <div class="historical-credits" aria-label={label}>
    {#if !compact}<span>{label}: </span>{/if}
    {#each sources as source,i (JSON.stringify([source.attribution,source.source,source.terms]))}
      {#if i>0}<span> · </span>{/if}<a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)
    {/each}
    {#if !compact && fromNed(sources)}<div class="ned-credit"><NedCredit/></div>{/if}
  </div>
{/if}
<style>
  .historical-credits { color:var(--muted); font-size:10px; font-weight:400; line-height:1.45; margin:4px 0; overflow-wrap:anywhere; }
</style>
