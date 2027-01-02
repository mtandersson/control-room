<script lang="ts">
  import type { HistoricalUsual, HistoricalUsualType } from '../api/generated/types.gen';
  import { formatValue } from './model';
  import { typeName } from './live-power';
  import { confidenceOf, typicalRange } from './normal-range';
  let { usual, absent }: { usual: HistoricalUsual | null; absent: string } = $props();
  const seasonCount = (row: HistoricalUsualType) => row.seasons.filter((s) => s.used).length;
</script>

<div class="usual" aria-label="Historically aligned usual production">
  <h4>Usual production · same local hour</h4>
  {#if usual}
    {#if usual.local_start}<p>{usual.local_start} ({usual.timezone})</p>{/if}
    {#if usual.unavailable}<p role="status">{usual.unavailable}</p>{/if}
    <dl>
      {#each usual.types as row (row.type)}
        <div class="type">
          <dt>{typeName(row.type)}</dt>
          <dd>
            {#if row.range}
              <strong title={row.source ? `Source: ${row.source.attribution}` : undefined}>
                {formatValue(row.range.normal)} MW
              </strong>
              <span>
                {confidenceOf(row.range, row.days) === 'preliminary' ? 'preliminary median' : 'median'}
              </span>
              <p>
                {#if typicalRange(row.range)}Middle 50%: {formatValue(row.range.q25!)} to {formatValue(
                    row.range.q75!,
                  )} MW ·
                {/if}
                Outer 5th–95th: {formatValue(row.range.low)} to {formatValue(row.range.high)} MW · {row.days} days
                from {seasonCount(row)} seasons
              </p>
              {#if row.source}<span class="sr-only">Source: {row.source.attribution}</span>{/if}
            {:else}<span>Unavailable</span>{#if !usual.unavailable && row.unavailable}<p>
                  {row.unavailable}
                </p>{/if}{/if}
            {#if row.seasons.length}
              <details>
                <summary>Comparable days by year</summary>
                <ul>
                  {#each row.seasons as season (season.year)}
                    <li>
                      {season.year}: {season.comparable_days}/{season.eligible_days} comparable days{season.used
                        ? ' · used'
                        : ' · not used'}
                    </li>
                  {/each}
                </ul>
              </details>
            {/if}
          </dd>
        </div>
      {/each}
    </dl>
    <p>
      Use complete same-local-hour readings from up to 22 days on either side of the selected date and ±15
      days around each of the three previous annual anniversaries. The selected date and intervals not yet
      completed are excluded. 7–29 comparable days give a preliminary normal; 30 or more an established
      normal. Source-declared preliminary measurements may be included, with that status in the source credit.
      No repeated or skipped clock-change hours.
    </p>
    <p>
      Normal and actual readings include later imports and revisions. Older Grid intervals may have inferred
      durations; stored coverage is not proof of complete underlying measurements.
    </p>
  {:else}
    <p>{absent}</p>
  {/if}
</div>

<style>
  .usual {
    margin-top: 10px;
    padding-top: 9px;
    border-top: 1px solid var(--line);
    font-size: 12px;
  }
  h4 {
    font-size: 12px;
    margin: 0 0 4px;
  }
  p,
  span,
  li {
    color: var(--muted);
    line-height: 1.45;
    font-size: 11px;
  }
  p {
    margin: 4px 0;
    overflow-wrap: anywhere;
  }
  dl {
    margin: 0;
  }
  .type {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.6fr);
    gap: 8px;
    padding: 6px 0;
    border-bottom: 1px solid var(--line);
  }
  dt,
  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  strong {
    font-variant-numeric: tabular-nums;
  }
  summary {
    cursor: pointer;
    font-size: 11px;
    line-height: 1.4;
    padding: 4px 0;
  }
  summary:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  ul {
    padding-left: 16px;
    margin: 4px 0;
  }
</style>
