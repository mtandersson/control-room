<script lang="ts">
  import MapDetailPanel from './MapDetailPanel.svelte';
  import PriceChart from './PriceChart.svelte';
  import PriceTable from './PriceTable.svelte';
  import type { EuropeSnapshot } from '../api/generated/types.gen';
  import type { LinkIdentity } from './link-model';
  import type { Theme } from './theme';
  import { LINK_HISTORY_HOURS, findLink, flowHistory, linkId, linkMeasures } from './link-model';
  import { capacityName, ENTSOE } from './europe-model';
  import { formatInstant, formatValue, iso } from './model';
  import { note, provider } from './live-text';
  import { loadLevel, shortZone } from './price-scale';

  let { link, frame, when, now, loading, error, theme, onClose }: {
    link: LinkIdentity; frame: EuropeSnapshot|null; when: number|null; now: number; loading: boolean;
    error: string; theme: Theme; onClose: () => void;
  } = $props();

  let a = $derived(shortZone(link.a)), b = $derived(shortZone(link.b));
  let border = $derived(findLink(frame, linkId(link)));
  let measures = $derived(linkMeasures(border, when));
  let end = $derived(when ?? now), from = $derived(end - LINK_HISTORY_HOURS * 3_600_000);
  let history = $derived(flowHistory(frame, link, end));
  let pending = $derived(!error && (loading || history === null || border?.flow_status === 'pending'));
  const signed = (value: number|null) => value === null ? 'Unavailable' : (value > 0 ? '+' : '') + formatValue(value);
  const mw = (value: number|null|undefined) => value == null ? 'Unavailable' : formatValue(value) + ' MW';
  let direction = $derived(measures.flow ? measures.flow.mw > 0 ? `${a} → ${b}` : measures.flow.mw < 0 ? `${b} → ${a}` : 'No net physical flow' : 'Direction unavailable');
  let kind = $derived(border?.capacity_kind ? capacityName[border.capacity_kind] : null);
</script>

<MapDetailPanel variant="link-panel" label={`${a} ↔ ${b} connection details`} title={`${a} ↔ ${b}`} {onClose}>
  <p class="subtitle">Physical interconnection · {when === null ? 'latest readings' : formatInstant(iso(when))}</p>
  {#if error}<p class="notice warn" role="status">{error}{#if frame} · Showing earlier reported values.{/if}</p>{/if}
  {#if border?.flow_status === 'stale'}<p class="warn notice">{note('stale')}</p>{/if}
  <section class="history" aria-label="Physical flow history">
    <div class="section-head"><h3>Physical flow history</h3><span class="range">24 h · MW</span></div>
    <p class="convention">Positive {a} → {b} · Negative {b} → {a}</p>
    {#if history?.length}
      <PriceChart readings={history} from={iso(from)} to={iso(end)} reference={iso(end)} referenceLabel={when === null ? 'Now' : 'Shown'} ink={theme} height={180} zeroLine/>
      <p class="notice">Measured intervals. Gaps are unknown, not zero.</p>
      <PriceTable readings={history} from={iso(from)} to={iso(end)} {provider} name="Flow" unit="MW (signed)" periodLabel="Interval"/>
    {:else if pending}
      <p class="empty" role="status">Reading connection history…</p>
    {:else}
      <p class="empty">No measured flow intervals available in this 24-hour window.</p>
    {/if}
  </section>

  <section class="reading" aria-label={when === null ? 'Latest measured flow' : 'Flow at shown time'}>
    <h3>{when === null ? 'Latest measured flow' : 'Flow at shown time'}</h3>
    {#if measures.flow}
      <div class="reading-line"><strong>{signed(measures.flow.mw)} <small>MW</small></strong><span>{direction}</span></div>
      <p class="notice">{formatInstant(measures.flow.at)} · {provider(measures.flow.source ?? ENTSOE)}</p>
    {:else}
      <p class="empty">{pending ? 'Reading flow…' : 'Physical flow unavailable for this time.'}</p>
    {/if}
    {#if kind}<p class="notice">{kind} at the flow timestamp</p>{/if}
    {#if measures.maximum !== null}
      {#if measures.share !== null}
        <p class="capacity-line"><strong>{measures.share} % of {mw(measures.maximum)}</strong></p>
        <div class="track" aria-hidden="true"><i class={loadLevel(measures.share)} style:width={`${Math.min(100, measures.share)}%`}></i></div>
      {:else}
        <p class="capacity-line"><strong>{mw(measures.maximum)}</strong>{measures.tradeLimit ? ' · limits trade, not physical flow' : ' · share unavailable'}</p>
      {/if}
    {:else}<p class="notice">Capacity in the measured direction unavailable{measures.flow?.mw === 0 ? ' (no flow direction)' : ''}.</p>{/if}
  </section>

  <section class="market" aria-label="Market signals at the flow timestamp">
    <h3>Market signals</h3>
    <dl><div><dt>Price spread</dt><dd>{signed(measures.spread)}{measures.spread !== null ? ' €/MWh' : ''}</dd></div>
      <div><dt>Estimated flow value</dt><dd>{signed(measures.value)}{measures.value !== null ? ' €/h' : ''}</dd></div></dl>
    <p class="notice">Receiving minus sending price at the flow timestamp, multiplied by measured MW for the estimated value. Excludes losses and trading costs.</p>
  </section>

  <section class="capacity" aria-label="Directional capacity">
    <h3>Directional capacity</h3>
    {#if kind}<p class="notice">{kind}{#if measures.directional} · applicable {formatInstant(measures.directional.at)}{/if}</p>{/if}
    <dl><div><dt>{a} → {b}</dt><dd>{mw(measures.directional?.a_to_b)}</dd></div>
      <div><dt>{b} → {a}</dt><dd>{mw(measures.directional?.b_to_a)}</dd></div></dl>
    <p class="notice">Flow-based maximum is what one connection could carry on its own, not a fixed physical limit. These values cannot all be reached at once and must not be added. NTC and offered day-ahead capacity describe trade; physical flow can exceed them.</p>
  </section>
</MapDetailPanel>
<style>
  .subtitle { font-size:12px; color:var(--muted); margin:0 0 12px; }
  section { border-top:1px solid var(--line); padding:10px 0 0; margin-top:12px; }
  h3 { margin:0 0 4px; font-size:13px; font-weight:650; }
  .section-head { display:flex; justify-content:space-between; align-items:baseline; gap:8px; }
  .range, .convention { color:var(--muted); font-size:11px; }
  .convention { margin:0 0 4px; }
  .notice { margin:4px 0 0; color:var(--muted); font-size:11px; line-height:1.45; }
  .warn { color:var(--map-warn); }
  .empty { color:var(--muted); font-size:12px; margin:10px 0; }
  .reading-line { display:flex; align-items:baseline; flex-wrap:wrap; gap:6px 12px; font-variant-numeric:tabular-nums; }
  .reading-line strong { font-size:30px; line-height:1.2; }
  .reading-line small { font-size:14px; color:var(--muted); }
  .reading-line span { font-size:13px; }
  .capacity-line { font-size:12px; margin:4px 0; font-variant-numeric:tabular-nums; }
  .track { height:7px; background:var(--track); border-radius:4px; overflow:hidden; }
  .track i { display:block; height:100%; background:var(--accent); }
  .track .warn { background:var(--map-warn); }
  .track .full { background:var(--map-full); }
  dl { margin:4px 0; }
  dl > div { display:flex; justify-content:space-between; align-items:baseline; gap:8px; padding:4px 0; border-top:1px solid var(--line); }
  dt { color:var(--muted); font-size:12px; }
  dd { margin:0; text-align:right; font-size:13px; font-weight:650; font-variant-numeric:tabular-nums; }
</style>
