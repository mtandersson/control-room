<script lang="ts">
  import type { ColourStop } from './price-scale';
  let {
    stops,
    variant,
    label,
    missing,
  }: {
    stops: readonly ColourStop[];
    variant: 'map' | 'wall' | 'area' | 'flow';
    label: string;
    missing?: string;
  } = $props();
  const classes = {
    map: 'scale map-scale',
    wall: 'scale wall-scale',
    area: 'chart-scale',
    flow: 'flow-scale',
  };
  let gradient = $derived(
    stops.length === 1
      ? stops[0].color
      : `linear-gradient(90deg in srgb, ${stops.map((s) => `${s.color} ${s.position}%`).join(', ')})`,
  );
  let fallback = $derived(
    stops.length === 1
      ? stops[0].color
      : `linear-gradient(90deg, ${stops.map((s) => `${s.color} ${s.position}%`).join(', ')})`,
  );
</script>

<div class={['gradient-scale', classes[variant]]} role="group" aria-label={label}>
  {#if stops.length}
    <div class="range" role="img" aria-label={`${label}: ${stops.map((s) => s.label).join(', ')}`}>
      <i class="gradient" style:--gradient={gradient} style:--fallback={fallback}></i>
      <div class="ticks" aria-hidden="true">
        {#each stops as stop, i (stop.value)}<span
            class={{ first: i === 0 && stops.length > 1, last: i === stops.length - 1 && stops.length > 1 }}
            style:left={`${stop.position}%`}
          >
            {stop.label}
          </span>{/each}
      </div>
    </div>
  {/if}
  {#if missing}<span class="missing"><i style:background={missing}></i>no price</span>{/if}
</div>

<style>
  .gradient-scale {
    display: flex;
    align-items: flex-start;
    gap: 9px;
    color: var(--muted);
    font-size: 10px;
    font-variant-numeric: tabular-nums;
    min-width: 0;
  }
  .map-scale {
    margin-top: 4px;
  }
  .chart-scale {
    margin: 8px 0 0;
    max-width: 440px;
  }
  .range {
    flex: 1;
    min-width: 0;
  }
  .gradient {
    display: block;
    height: 10px;
    background: var(--fallback);
    border-radius: 2px;
  }
  @supports (background: linear-gradient(90deg in srgb, black, white)) {
    .gradient {
      background: var(--gradient);
    }
  }
  .ticks {
    position: relative;
    height: 16px;
    margin-top: 2px;
  }
  .ticks span {
    position: absolute;
    transform: translateX(-50%);
    white-space: nowrap;
  }
  .ticks .first {
    transform: none;
  }
  .ticks .last {
    transform: translateX(-100%);
  }
  .missing {
    text-align: center;
    white-space: nowrap;
    flex: 0 0 auto;
  }
  .missing i {
    display: block;
    height: 10px;
    margin-bottom: 2px;
    border-radius: 2px;
  }
  @media (max-width: 680px) {
    .gradient-scale {
      gap: 6px;
      font-size: 9px;
    }
  }
</style>
