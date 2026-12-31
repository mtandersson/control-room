<script lang="ts">
  import NedCredit from './NedCredit.svelte';
  import type { LiveData } from './live-data.svelte';
  let { data }: { data: LiveData } = $props();
  // What both answers use is named once.
  let sources = $derived([...new Map([...data.europe?.sources ?? [], ...data.snapshot?.sources ?? []].map(s => [s.attribution, s])).values()]);
  let rates = $derived(data.europe?.rates ?? []);
  const figure = (value: number) => value.toLocaleString('en-GB', { maximumSignificantDigits: 6 });
</script>

{#if sources.length}
  <section class="panel"><h2>Prices, flows, capacity and consumption</h2><ul>{#each sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>
{:else if !data.error}<p role="status">Fetching from the sources…</p>{/if}
{#if rates.length}
  <section class="panel"><h2 id="rates-title">Exchange rates</h2>
    <p class="notice">Prices set in another currency are converted with the rate of their own delivery day. On weekends and holidays the last rate before applies.</p>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must be reachable by keyboard) -->
    <div class="table-scroll" role="region" aria-labelledby="rates-title" tabindex="0"><table>
      <thead><tr><th scope="col">Currency</th><th scope="col">Per €</th><th scope="col">Date</th><th scope="col">Source</th></tr></thead>
      <tbody>{#each rates as rate (rate.currency)}<tr><th scope="row">{rate.currency}</th><td>{figure(rate.per_euro)}</td><td>{rate.date}{#if rate.status !== 'ok'} <span class="warn">Last refresh failed</span>{/if}</td><td><a href={rate.source.source} rel="noreferrer" target="_blank">{rate.source.attribution}</a> (<a href={rate.source.terms} rel="noreferrer" target="_blank">terms</a>)</td></tr>{/each}</tbody>
    </table></div>
  </section>
{/if}
<section class="panel"><h2>Production and grid frequency</h2><p class="notice">Production and consumption come from ENTSO-E via Rebase. Danish generation uses <a href="https://www.energidataservice.dk/tso-electricity/ElectricityProdex5MinRealtime">Energinet</a> via Rebase, preliminary five-minute values averaged hourly under <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>. Great Britain uses Elexon, Türkiye EPİAŞ via Rebase, and Ireland's consumption is EirGrid's via Rebase. The Netherlands uses NED via Rebase, with ENTSO-E for the hours that NED does not have yet. Frequency: Svenska kraftnät (Nordic), MAVIR (continental), Elexon BMRS (Great Britain) and EirGrid (Ireland).</p><NedCredit/></section>

<style>
  section { margin-bottom: 14px; }
  .table-scroll { overflow-x: auto; margin-top: 8px; }
  table { width: auto; font-size: 12px; }
  th, td { text-align: left; padding: 6px 14px 6px 0; }
  thead th { text-transform: none; letter-spacing: 0; }
  li { margin: 4px 0; font-size: 12px; }
</style>
