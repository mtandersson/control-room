<script lang="ts">
  import type { BackfillProgress, BackfillKind, BackfillAvailability } from '../api/generated/types.gen';
  import { stamp } from './coverage-model';
  import { sourceName } from './source-display';
  let { report }: { report: BackfillProgress } = $props();
  const status: Record<BackfillAvailability, string> = {
    enabled: 'Enabled — configured plan',
    disabled: 'Disabled — history days set to zero',
    offline: 'Offline — no upstream reads',
    unavailable: 'Unavailable — no durable eligible plan',
  };
  const measure: Record<BackfillKind, string> = {
    price: 'Day-ahead price', consumption: 'Consumption (load / storage)',
    generation: 'Generation', flow: 'Physical flow',
  };
  let counts = $derived(report.counts);
  const number = (value: number) => value.toLocaleString('en-GB');
</script>

<section class="backfill-progress" aria-labelledby="backfill-title">
  <header>
    <div><h3 id="backfill-title">Historical backfill · job progress</h3><span>{status[report.availability]}</span></div>
    <small>Persisted audit: {stamp(report.generated_at)}</small>
  </header>
  {#if counts}
    <div class="job-states" aria-label="Persisted historical job states">
      <article><span>Complete markers</span><strong>{number(counts.completed)} <small>/ {number(counts.total)} chunks</small></strong></article>
      <article><span>No attempt marker</span><strong>{number(counts.pending)}</strong></article>
      <article><span>Retry due</span><strong>{number(counts.retry_due)}</strong></article>
      <article><span>Retry cooldown</span><strong>{number(counts.retry_waiting)}</strong></article>
    </div>
    <p class="attempts">Latest persisted attempt: {stamp(counts.last_attempt)}. {number(counts.empty)} empty, {number(counts.partial)} partial and {number(counts.failed)} failed latest bulk attempts within retries; {number(counts.repair_attempts)} chunks have a separate repair attempt.
      {#if counts.next_retry !== null} Earliest cooldown ends: {stamp(counts.next_retry)} (not a scheduled execution time).{/if}
    </p>
    {#if counts.last_attempt !== null && counts.last_attempt > report.generated_at}<p role="status" class="attempts">A stored attempt is ahead of the audit clock. The worker treats incomplete future-dated attempts as retryable rather than waiting on that timestamp.</p>{/if}
    <details>
      <summary>By source and delivery window ({report.sources.length} groups)</summary>
      <p class="attempts">Recent priority: {stamp(report.recent_from)} – {stamp(report.to)}. Aligned weekly and monthly chunks can start before this window; each canonical job is counted once. Deeper collection and repair retain their existing reserved turns.</p>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (keyboard-scrollable region) -->
      <div class="progress-scroll" tabindex="0" role="region" aria-label="Historical backfill progress by source and window">
        <table>
          <thead><tr><th scope="col">Source / reader</th><th scope="col">Delivery window</th><th scope="col">Complete / total</th><th scope="col">No attempt</th><th scope="col">Retry due</th><th scope="col">Cooldown</th><th scope="col">Latest attempt</th></tr></thead>
          <tbody>
            {#each report.sources as row (`${row.source}/${row.kind}/${row.window}`)}
              <tr>
                <th scope="row">{sourceName(row.source)}<small>{measure[row.kind]}</small></th>
                <td>{row.window==='recent'?'Recent priority':'Deep history'}<small>{stamp(row.from)} – {stamp(row.to)}</small></td>
                <td class="numeric">{number(row.counts.completed)} / {number(row.counts.total)}</td>
                <td class="numeric">{number(row.counts.pending)}</td>
                <td class="numeric">{number(row.counts.retry_due)}</td>
                <td class="numeric">{number(row.counts.retry_waiting)}<small>{number(row.counts.empty)} empty · {number(row.counts.partial)} partial · {number(row.counts.failed)} failed (all retries)</small>{#if row.counts.next_retry !== null}<small>Earliest cooldown end: {stamp(row.counts.next_retry)}</small>{/if}</td>
                <td>{stamp(row.counts.last_attempt)}<small>{number(row.counts.repair_attempts)} chunks with repair marker</small></td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </details>
  {:else}
    <p>No current durable eligible plan to count. Existing measurements below remain independent of job progress.</p>
  {/if}
  <p class="attempts"><strong>Job state is not measured coverage.</strong> Complete markers describe successful recorded chunk reads, not a fully measured grid. A chunk with no marker may already be locally complete and skipped by the worker. Empty replies, retries and later repair attempts never imply measured intervals. The denominator includes only currently configured, rights-cleared range readers, and changes with the delivery window and configuration; it is not an ETA. Observation age, cadence, estimates and gaps are reported separately below.</p>
</section>
<style>
  .backfill-progress{border:1px solid var(--line);border-radius:10px;padding:14px;margin:12px 0;background:var(--card);min-width:0}
  header{display:flex;justify-content:space-between;align-items:flex-start;gap:12px;flex-wrap:wrap}
  h3{margin:0 0 4px;font-size:1.05rem}
  header span,header small,.attempts{font-size:.82rem;color:var(--muted)}
  .job-states{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:8px;margin:12px 0}
  .job-states article{border:1px solid var(--line);border-radius:7px;padding:10px;min-width:0}
  .job-states span{font-size:.8rem;color:var(--muted);display:block}
  .job-states strong{font-size:1.25rem;font-variant-numeric:tabular-nums;display:block;margin-top:3px;overflow-wrap:anywhere}
  .job-states strong small{font-size:.7rem;font-weight:400;color:var(--muted)}
  .attempts{line-height:1.4;margin:8px 0}
  details{margin:10px 0}summary{cursor:pointer;font-weight:600;min-height:32px;align-content:center}
  .progress-scroll{max-width:100%;overflow:auto;border:1px solid var(--line);border-radius:6px}
  table{width:100%;min-width:850px;border-collapse:collapse;font-size:.81rem}
  th,td{padding:9px;text-align:left;vertical-align:top;border-bottom:1px solid var(--line)}
  tbody tr:last-child>*{border-bottom:none}
  tbody th{font-weight:550;min-width:150px}
  td small,th small{display:block;color:var(--muted);font-size:.74rem;line-height:1.3;margin-top:3px;font-weight:400}
  .numeric{text-align:right;font-variant-numeric:tabular-nums}
  @media(max-width:700px){.job-states{grid-template-columns:repeat(2,minmax(0,1fr))}}
  @media(max-width:360px){.backfill-progress{padding:10px}.job-states article{padding:7px}.job-states strong{font-size:1.05rem}}
</style>
