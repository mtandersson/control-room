<script lang="ts">
  import { onMount } from 'svelte';
  import * as echarts from 'echarts/core';
  import { LineChart } from 'echarts/charts';
  import { GridComponent, MarkLineComponent, TooltipComponent } from 'echarts/components';
  import { SVGRenderer } from 'echarts/renderers';
  import type { EChartsType } from 'echarts/core';
  import type { Reading } from './model';
  import { formatDate, formatTime, stepPoints } from './model';
  echarts.use([LineChart, GridComponent, MarkLineComponent, TooltipComponent, SVGRenderer]);
  let { readings, from, to, reference, referenceLabel = 'Demo now' }: { readings: Reading[]; from: string; to: string; reference: string; referenceLabel?:string } = $props();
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
    chart?.setOption({
      animation: false,
      grid: { top: 24, left: 44, right: 12, bottom: 42 },
      textStyle: { fontFamily: 'system-ui, sans-serif', color: '#b2c4d2' },
      tooltip: { trigger: 'axis', renderMode: 'richText', backgroundColor: '#14283a', textStyle: { color: '#eaf2f8' }, confine: true },
      xAxis: { type: 'time', min: fromInstant, max: toInstant, splitNumber: 4, axisLabel: { color: '#a3bbc9', hideOverlap: true, fontSize: 10, formatter: (v: number) => `${formatDate(new Date(v).toISOString()).split(',')[0]}\n${formatTime(new Date(v).toISOString())}` } },
      yAxis: { type: 'value', axisLabel: { fontSize: 10, color: '#a3bbc9' }, splitLine: { lineStyle: { color: '#263a48' } } },
      series: [{ type: 'line', data, symbol: 'none', connectNulls: false, lineStyle: { color: '#73e0d1', width: 2 },
        markLine: { silent: true, symbol: 'none', label: { color: '#f4d28e' }, data: referenceInstant >= fromInstant && referenceInstant <= toInstant ? [{ name: referenceLabel, xAxis: referenceInstant, lineStyle: { color: '#f4d28e' }, label: { formatter: referenceLabel } }] : [] },
      }],
    }, { notMerge: true });
  });
</script>
<div class="chart" bind:this={container} aria-hidden="true"></div>
<style>.chart { width:100%; min-width:0; height:230px; }</style>
