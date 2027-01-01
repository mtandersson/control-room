<script lang="ts">
  import type { Credit } from '../api/generated/types.gen';
  import SourceCredit from './SourceCredit.svelte';
  import SourcesLink from './SourcesLink.svelte';
  import { creditKey, entsoeCredit } from './source-display';
  let { entries, label, grouped=false }: { entries: {credit:Credit; context?:string}[];label:string;grouped?:boolean } = $props();
  let unique = $derived([...new Map(entries.map(({credit})=>[creditKey(credit),credit])).values()]);
  let direct = $derived(unique.some(credit=>entsoeCredit(credit)==='direct'));
  let rebase = $derived(unique.some(credit=>entsoeCredit(credit)==='rebase'));
  let full = $derived(unique.filter(credit=>!entsoeCredit(credit)));
  const detailKey = (entry: typeof entries[number]) => JSON.stringify([creditKey(entry.credit),entry.context]);
  let details = $derived([...new Map((grouped ? entries : entries.filter(({credit})=>!!entsoeCredit(credit))).map(entry=>[detailKey(entry),entry])).values()]);
</script>
{#if entries.length}
  <div class="source-summary">
    {#if direct || rebase}<p class="short-credit">ENTSO-E Transparency Platform{direct && rebase ? ' (direct and via Rebase Grid API)' : rebase ? ' via Rebase Grid API' : ''}</p>{/if}
    {#each full as credit (creditKey(credit))}<p class="full-credit"><SourceCredit {credit}/></p>{/each}
    {#if details.length}
      <details class="credit-details">
        <summary aria-label={label+' details'}>{label === 'Observed peak sources' ? 'Peak sources' : 'Source details'}</summary>
        <ul>{#each details as entry (detailKey(entry))}<li>{#if entry.context}<strong>{entry.context}: </strong>{/if}<SourceCredit credit={entry.credit} dot/></li>{/each}</ul>
        <SourcesLink/>
      </details>
    {/if}
  </div>
{/if}
<style>
  .source-summary { color:var(--muted); font-size:10px; line-height:1.45; overflow-wrap:anywhere; }
  p { margin:2px 0; }
  summary { cursor:pointer; padding:4px 0; min-height:24px; width:fit-content; color:var(--accent); text-decoration:underline; text-underline-offset:2px; }
  ul { margin:3px 0 6px; padding-left:16px; }
  li { margin:4px 0; }
</style>
