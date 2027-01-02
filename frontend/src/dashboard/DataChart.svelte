<script lang="ts">
  import { onMount } from 'svelte';
  import { mountSvgChart } from './chart-lifecycle';
  import * as echarts from 'echarts/core';
  import { LineChart } from 'echarts/charts';
  import { GridComponent, LegendComponent, TooltipComponent } from 'echarts/components';
  import { SVGRenderer } from 'echarts/renderers';
  import type { StoredSeries } from '../api/generated/types.gen.ts';
  import type { Observation } from './explorer';
  import { place, stamp } from './explorer';
  import { intervalChartData } from './explorer-preview';
  import type { Theme } from './theme';
  echarts.use([LineChart, GridComponent, LegendComponent, TooltipComponent, SVGRenderer]);
  let {
    points,
    series,
    from,
    to,
    theme,
    inspect,
    history = false,
  }: {
    points: Observation[];
    series: StoredSeries[];
    from: number;
    to: number;
    theme: Theme;
    inspect: (row: Observation) => void;
    history?: boolean;
  } = $props();
  let container: HTMLDivElement;
  let chart = $state.raw<echarts.EChartsType>();
  onMount(() =>
    mountSvgChart(container, (instance) => {
      chart = instance;
      instance.on('click', (event) => {
        const row = (event.data as { row?: Observation })?.row;
        if (row) inspect(row);
      });
    }),
  );
  $effect(() => {
    chart?.setOption(
      {
        animation: false,
        useUTC: true,
        color: [
          theme.dark ? '#72e3cf' : '#087b70',
          theme.mix.hydro,
          theme.warn,
          theme.mix.nuclear,
          theme.mix.burned,
          theme.mix.solar,
          theme.full,
          theme.axis,
        ],
        legend: {
          type: 'scroll',
          top: 0,
          textStyle: { color: theme.axis },
          pageTextStyle: { color: theme.axis },
        },
        grid: { left: 10, right: 24, top: 50, bottom: 10, containLabel: true },
        tooltip: { trigger: 'item', renderMode: 'richText', confine: true },
        xAxis: {
          type: 'time',
          min: from * 1000,
          max: to * 1000,
          axisLabel: {
            color: theme.axis,
            ...(history ? { hideOverlap: true } : {}),
            formatter: (t: number) =>
              history
                ? to - from > 86400
                  ? stamp(t / 1000).slice(0, 10)
                  : stamp(t / 1000).slice(5, 16)
                : stamp(t / 1000).slice(11, 16),
          },
        },
        yAxis: {
          type: 'value',
          ...(history && series.every((s) => s.measure === 'exchange_rate') ? { scale: true } : {}),
          axisLabel: { color: theme.axis },
          splitLine: { lineStyle: { color: theme.grid } },
        },
        series: series.map((s) => {
          const data = intervalChartData(points, s.id, from, to);
          return {
            name: [place(s), s.source, s.variant].filter(Boolean).join(' · '),
            type: 'line',
            symbolSize: history ? 3 : 5,
            connectNulls: false,
            data,
            tooltip: {
              formatter: (p: { data: { row: Observation } }) => {
                const r = p.data.row;
                if (!r || r[3] === null || r[6]) return '';
                return (
                  [place(s), s.source, s.variant].filter(Boolean).join(' · ') +
                  '\n' +
                  stamp(r[1]) +
                  ' – ' +
                  stamp(r[2]) +
                  ' UTC\n' +
                  r[3] +
                  ' ' +
                  s.unit +
                  (history ? (r[4] ? ' · Estimated' : ' · Recorded') : '')
                );
              },
            },
          };
        }),
      },
      true,
    );
  });
</script>

<div bind:this={container}></div>

<style>
  div {
    height: 245px;
  }
</style>
