<script lang="ts">
  import { onMount } from 'svelte';
  import * as echarts from 'echarts/core';
  import { CustomChart, LineChart } from 'echarts/charts';
  import { GridComponent, MarkLineComponent, TooltipComponent } from 'echarts/components';
  import { SVGRenderer } from 'echarts/renderers';
  import type { EChartsType } from 'echarts/core';
  import type { Reading } from './model';
  import { chartTick, formatDay, formatValue, iso, stepPoints } from './model';
  const dayOf = (ms: number) => formatDay(iso(ms));
  echarts.use([CustomChart, LineChart, GridComponent, MarkLineComponent, TooltipComponent, SVGRenderer]);
  let { readings, from, to, reference, referenceLabel = 'Now', colorFor, ink, height = 230, dates = false, zeroLine = false }: { readings: Reading[]; from: string; to: string; reference: string; referenceLabel?:string; colorFor?:(value:number)=>string; ink?:{axis:string;grid:string}; height?:number; /** Axis and tooltip name days, not clock times. */ dates?:boolean; zeroLine?:boolean } = $props();
  let container: HTMLDivElement;
  let chart = $state<EChartsType | null>(null);
  onMount(() => {
    const instance = echarts.init(container, undefined, { renderer: 'svg' });
    chart = instance;
    const resize = new ResizeObserver(() => instance.resize()); resize.observe(container);
    return () => { resize.disconnect(); instance.dispose(); };
  });
  $effect(() => {
    const data = stepPoints(readings);
    const referenceInstant = Date.parse(reference);
    const fromInstant = Date.parse(from), toInstant = Date.parse(to);
    const marks = [...(referenceInstant >= fromInstant && referenceInstant <= toInstant ? [{ name: referenceLabel, xAxis: referenceInstant, lineStyle: { color: ink ? ink.axis : '#f4d28e' }, label: { formatter: referenceLabel } }] : []), ...(zeroLine ? [{ name: 'Zero', yAxis: 0, lineStyle: { color: ink?.axis ?? '#a3bbc9' }, label: { formatter: '' } }] : [])];
    const markLine = { silent: true, symbol: 'none', label: { color: ink ? ink.axis : '#f4d28e' }, data: marks };
    chart?.setOption({
      animation: false,
      grid: { top: 24, left: 44, right: 12, bottom: 42 },
      textStyle: { fontFamily: 'system-ui, sans-serif', color: ink?.axis ?? '#b2c4d2' },
      tooltip: { trigger: colorFor ? 'item' : 'axis', renderMode: 'richText', backgroundColor: '#14283a', textStyle: { color: '#eaf2f8' }, confine: true },
      xAxis: { type: 'time', min: fromInstant, max: toInstant, splitNumber: 3, axisLabel: { color: ink?.axis ?? '#a3bbc9', hideOverlap: true, fontSize: 10, formatter: dates ? dayOf : chartTick } },
      yAxis: { type: 'value', axisLabel: { fontSize: 10, color: ink?.axis ?? '#a3bbc9' }, splitLine: { lineStyle: { color: ink?.grid ?? '#263a48' } } },
      series: [colorFor
        // One bar per delivery interval, coloured by its own price.
        ? { type: 'custom', markLine,
          tooltip: { formatter: (p: any) => `${dates ? dayOf(p.value[0]) : chartTick(p.value[0]).replace('\n', ' ')}\n${formatValue(p.value[1])}` }, data: readings.map(r => [Date.parse(r.start), r.value, Date.parse(r.end)]), encode: { x: [0, 2], y: 1 },
          renderItem: (_: unknown, api: any) => {
            const value = api.value(1) as number;
            const [x0, y] = api.coord([api.value(0), value]), [x1, zero] = api.coord([api.value(2), 0]);
            return { type: 'rect', shape: { x: x0, y: Math.min(y, zero), width: Math.max(1, x1 - x0 - 0.5), height: Math.max(1.5, Math.abs(zero - y)) }, style: { fill: colorFor(value) } };
          } }
        : { type: 'line', data, symbol: 'none', connectNulls: false, lineStyle: { color: ink ? ink.axis : '#73e0d1', width: 2 }, markLine }],
    }, { notMerge: true });
  });
</script>
<div class="chart" bind:this={container} style:height={`${height}px`} aria-hidden="true"></div>
<style>.chart { width:100%; min-width:0; }</style>
