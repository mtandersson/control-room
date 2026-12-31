<script lang="ts">
  import { onMount } from 'svelte';
  import { mountSvgChart } from './chart-lifecycle';
  import * as echarts from 'echarts/core';
  import { BarChart } from 'echarts/charts';
  import { GridComponent, TooltipComponent } from 'echarts/components';
  import { SVGRenderer } from 'echarts/renderers';
  import type { EChartsType } from 'echarts/core';
  import type { DefaultLabelFormatterCallbackParams } from 'echarts';
  import type { Theme } from './theme';
  import { FUELS, GROUPS, partial, present, share } from './mix-model';
  import type { Period } from './mix-model';
  echarts.use([BarChart, GridComponent, TooltipComponent, SVGRenderer]);
  let { periods, asShare, theme }: { periods: Period[]; asShare: boolean; theme: Theme } = $props();
  let container: HTMLDivElement;
  let chart = $state<EChartsType|null>(null);
  let width = $state(0);
  onMount(() => mountSvgChart(container, instance => chart = instance, () => width = container.clientWidth));
  const twh = (gwh: number) => `${(gwh / 1000).toFixed(gwh < 9950 ? 2 : 1)} TWh`;
  function describe(p: Period) {
    const line = (name: string, gwh: number, key: string) => `${name}${p.short.has(key) ? '†' : ''}  ${share(gwh, p.total)?.toFixed(1) ?? '–'} %  ${twh(gwh)}`;
    const lines = [...GROUPS].reverse().flatMap(g => {
      const gwh = p.groups[g.id];
      if (!present(gwh)) return [];
      const fuels = g.id === 'burned' ? FUELS.filter(([id]) => p.types[id]) : [];
      return [line(g.name, gwh!, g.id), ...(fuels.length > 1 ? fuels.map(([id, name]) => `   ${line(name, p.types[id], id)}`) : [])];
    });
    return [`${p.id}${partial(p) ? ` (${p.months} months)` : ''}${p.estimated ? ', includes estimates' : ''}`, ...lines, `Total  ${twh(p.total)}`].join('\n');
  }
  $effect(() => {
    const drawn = GROUPS.filter(g => periods.some(p => present(p.groups[g.id])));
    // Figures inside the bars only where they fit.
    const labels = asShare && width / Math.max(1, periods.length) > 50;
    chart?.setOption({
      animation: false,
      grid: { top: 14, left: 48, right: 8, bottom: 28 },
      textStyle: { fontFamily: 'system-ui, sans-serif', color: theme.axis },
      tooltip: { trigger: 'axis', axisPointer: { type: 'shadow' }, renderMode: 'richText', backgroundColor: '#14283a', textStyle: { color: '#eaf2f8', fontSize: 12 }, confine: true,
        formatter: (items: DefaultLabelFormatterCallbackParams | DefaultLabelFormatterCallbackParams[]) => {
          const first = Array.isArray(items) ? items[0] : items;
          const period = first && periods[first.dataIndex];
          return period ? describe(period) : '';
        } },
      xAxis: { type: 'category', data: periods.map(p => p.id + (partial(p) ? '*' : '')), axisTick: { show: false }, axisLine: { lineStyle: { color: theme.grid } }, axisLabel: { color: theme.axis, fontSize: 11, hideOverlap: true } },
      yAxis: { type: 'value', max: asShare ? (range: { max: number }) => Math.max(100, range.max) : undefined, axisLabel: { color: theme.axis, fontSize: 11, formatter: asShare ? '{value} %' : '{value}' }, splitLine: { lineStyle: { color: theme.grid } } },
      series: drawn.map(g => ({
        type: 'bar', stack: 'mix', barMaxWidth: 46, itemStyle: { color: theme.mix[g.id], borderColor: theme.dark ? '#101e2c' : '#ffffff', borderWidth: 1 },
        data: periods.map(p => asShare ? share(p.groups[g.id], p.total) : p.groups[g.id] === undefined ? null : p.groups[g.id]! / 1000),
        label: { show: labels, fontSize: 11, color: g.id === 'hydro' || (theme.dark && g.id === 'nuclear') ? '#ffffff' : '#10181f', formatter: (p: DefaultLabelFormatterCallbackParams) => typeof p.value === 'number' && Number.isFinite(p.value) && p.value >= 7 ? `${Math.round(p.value)} %` : '' },
      })),
    }, { notMerge: true });
  });
</script>
<div class="chart" bind:this={container} aria-hidden="true"></div>
<style>.chart { width:100%; min-width:0; height:330px; }</style>
