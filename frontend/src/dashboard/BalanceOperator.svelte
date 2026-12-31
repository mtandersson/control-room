<script lang="ts">
  import type { BalancePart, balancePanel } from './balance-panel';
  import { formatInstant, formatValue } from './model';
  let { panel, at, difference, reasons, showUnavailableResidual = false }: {
    panel: ReturnType<typeof balancePanel>; at: number|null; difference: number|null;
    reasons?: Partial<Record<BalancePart,string>>; showUnavailableResidual?:boolean;
  } = $props();
  const time = (ms: number) => formatInstant(new Date(ms).toISOString());
  const signed = (mw: number) => `${mw > 0 ? '+' : ''}${formatValue(mw)}`;
  // As with connection magnitudes, don't label a tiny but nonzero flow zero.
  const signedNet = (mw: number) => mw !== 0 && Math.abs(mw) < 0.001 ? `${mw < 0 ? '-' : '+'}<0.001` : signed(mw);
  const direction = $derived(panel.net === null ? 'missing' : panel.net < 0 ? 'import' : panel.net > 0 ? 'export' : 'balanced');
</script>
<div class="operator-panel">
<div class="operator">
      <div class="totals">
        {#if panel.comparable}<p class="scale">{panel.scale === 0 ? 'Shared scale · no reported turnover' : `Shared scale · 0–${formatValue(panel.scale!)} MW`}</p>{/if}
        {#each panel.groups as group (group.key)}
          <div class="group" role="group" aria-label={group.key === 'in' ? 'Inflow' : 'Outflow'}>
            <div class="sum"><h4>{group.label} <span>reported</span></h4><strong>{group.total === null ? '—' : formatValue(group.total)}</strong><small>MW</small></div>
            <div class="detail">
              {#if panel.comparable}
                <div class="track" aria-hidden="true">
                  {#each group.parts as part (part.key)}
                    {#if part.reading && part.reading.mw > 0}<i class={part.key} style:width={`${panel.share(part.reading.mw)}%`}></i>{/if}
                  {/each}
                </div>
              {/if}
              <ul>{#each group.parts as part (part.key)}
                <li><span class="swatch {part.key}" aria-hidden="true"></span><span>{part.label}</span><strong>{part.reading ? formatValue(part.reading.mw) : '—'}</strong>
                  {#if at === null && part.reading}<small>Hour from {time(part.reading.at)}</small>
                  {:else if !part.reading}<small>{reasons?.[part.key] ?? 'Not reported'}</small>{/if}
                </li>
              {/each}</ul>
            </div>
          </div>
        {/each}
      </div>
      <div class="exchange" data-direction={direction} role="group" aria-label="Net exchange">
        <h4>Net exchange</h4>
        <strong class="net">{panel.net === null ? '—' : signedNet(panel.net)} <small>MW</small></strong>
        <p class="net-status">{panel.netStatus}</p>
        <p class="formula">Export − import</p>
        {#if difference !== null}
          <div class="residual"><span>Not accounted for (in − out)</span><strong>{signed(difference)} MW</strong></div>
        {:else if showUnavailableResidual}
          <div class="residual"><span>Not accounted for (in − out)</span><strong>Unavailable</strong></div>
        {/if}
      </div>
    </div>
</div>
<style>
  .operator-panel {
    container-type:inline-size;
    --balance-production:var(--accent);
    --balance-imports:color-mix(in srgb, var(--accent) 55%, var(--normal) 45%);
    --balance-load:var(--muted);
    --balance-storage:color-mix(in srgb, var(--muted) 50%, var(--normal) 50%);
    --balance-exports:color-mix(in srgb, var(--muted) 70%, var(--track) 30%);
  }
  .operator { display:grid; grid-template-columns:minmax(0,1fr) minmax(130px,.38fr); gap:12px; margin-top:8px; align-items:stretch; }
  .totals { min-width:0; }
  .scale { text-align:right; font-size:10px; margin:0 0 4px; }
  .group { display:grid; grid-template-columns:clamp(90px,23cqi,145px) minmax(0,1fr); align-items:start; gap:10px; padding:7px 0; }
  .group + .group { border-top:1px solid var(--line); }
  .sum { display:flex; flex-wrap:wrap; column-gap:4px; align-items:baseline; font-variant-numeric:tabular-nums; min-width:0; }
  h4 { font-size:12px; font-weight:650; margin:0; }
  .sum h4 { flex-basis:100%; color:var(--muted); font-size:11px; text-transform:uppercase; letter-spacing:.06em; margin-bottom:2px; }
  .sum h4 span { font-size:9px; font-weight:400; text-transform:none; letter-spacing:0; }
  .sum strong { font-size:clamp(17px,3cqi,23px); line-height:1.15; overflow-wrap:anywhere; }
  small { font-size:10px; color:var(--muted); font-weight:400; }
  .detail { min-width:0; padding-top:2px; }
  .track { height:14px; border-radius:4px; background:var(--track); overflow:hidden; display:flex; }
  .track i { display:block; height:100%; flex:none; }
  .track i + i { box-shadow:inset 1px 0 var(--card); }
  .production { background:var(--balance-production); }
  .imports { background:var(--balance-imports); }
  .load { background:var(--balance-load); }
  .storage { background:var(--balance-storage); }
  .exports { background:var(--balance-exports); }
  ul { list-style:none; margin:6px 0 0; padding:0; display:grid; gap:3px; grid-template-columns:repeat(auto-fit,minmax(min(126px,100%),1fr)); }
  li { display:grid; grid-template-columns:7px minmax(0,1fr) auto; align-items:baseline; gap:1px 4px; font-size:11px; color:var(--muted); }
  li strong { color:var(--normal); font-variant-numeric:tabular-nums; font-size:11px; font-weight:600; }
  li small { grid-column:2 / -1; }
  .swatch { width:7px; height:7px; border-radius:2px; align-self:center; }
  .exchange { --net-ink:var(--normal); background:var(--track); border:1px solid var(--line); border-radius:7px; padding:12px; display:flex; flex-direction:column; justify-content:center; min-width:0; }
  /* Match the directions used by the signed capacity bars. The amount's sign
     and explicit status remain available in both themes without color. */
  .exchange[data-direction=import] { --net-ink:var(--map-full); }
  .exchange[data-direction=export] { --net-ink:var(--map-positive,var(--accent)); }
  .exchange[data-direction=missing] { --net-ink:var(--muted); }
  .exchange h4 { color:var(--muted); }
  .net { color:var(--net-ink); text-align:right; font-size:clamp(22px,4cqi,32px); line-height:1.15; font-variant-numeric:tabular-nums; margin-top:5px; overflow-wrap:anywhere; }
  .net small { font-size:11px; white-space:nowrap; }
  .exchange .net-status { color:var(--net-ink); text-align:right; font-weight:600; font-size:12px; margin:3px 0 0; }
  .exchange .formula { text-align:right; font-size:10px; color:var(--muted); font-weight:400; margin:4px 0 0; }
  .residual { display:flex; flex-wrap:wrap; align-items:baseline; gap:4px 10px; border-top:1px solid var(--line); padding-top:7px; margin-top:10px; font-size:11px; color:var(--muted); }
  .residual strong { margin-left:auto; max-width:100%; text-align:right; overflow-wrap:anywhere; font-variant-numeric:tabular-nums; color:var(--normal); }
  @container (max-width:480px) {
    .operator { grid-template-columns:minmax(0,1fr); gap:8px; }
    .exchange { padding:8px 10px; }
  }
  @container (max-width:260px) {
    .group { grid-template-columns:minmax(0,1fr); gap:5px; }
    .sum h4 { flex-basis:auto; margin:0; }
  }
</style>
