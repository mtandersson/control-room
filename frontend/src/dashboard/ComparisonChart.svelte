<script lang="ts">
  import { onMount } from 'svelte';
  import * as echarts from 'echarts/core';
  import { LineChart } from 'echarts/charts';
  import { GridComponent, TooltipComponent } from 'echarts/components';
  import { SVGRenderer } from 'echarts/renderers';
  import type { EChartsType } from 'echarts/core';
  import { mountSvgChart } from './chart-lifecycle';
  import type { CompareRow } from './compare-history';
  import type { Theme } from './theme';
  import { formatDay, iso } from './model';

  echarts.use([LineChart, GridComponent, TooltipComponent, SVGRenderer]);
  let { rows, names, colours, theme, unit }: { rows: CompareRow[]; names: string[]; colours: string[]; theme: Theme; unit: string } = $props();
  let container: HTMLDivElement;
  let chart = $state<EChartsType|null>(null);
  const patterns = ['solid','dashed','dotted','solid'] as const;
  const symbols=['circle','rect','triangle','diamond'] as const;
  onMount(() => mountSvgChart(container, instance => { chart = instance; }));
  $effect(() => {
    chart?.setOption({
      animation:false,
      grid:{left:54,right:12,top:25,bottom:35},
      textStyle:{fontFamily:'system-ui, sans-serif',color:theme.axis},
      tooltip:{trigger:'axis',renderMode:'richText',confine:true,backgroundColor:'#14283a',textStyle:{color:'#eaf2f8'}},
      xAxis:{type:'time',min:rows[0]?.at,max:rows.at(-1)?.at,axisLabel:{color:theme.axis,hideOverlap:true,fontSize:10,formatter:(ms:number)=>formatDay(iso(ms))}},
      yAxis:{type:'value',name:unit,axisLabel:{color:theme.axis,fontSize:10},splitLine:{lineStyle:{color:theme.grid}}},
      series:names.map((name,i)=>({name,type:'line',data:rows.map(row=>[row.at,row.values[i]]),
        symbol:symbols[i],symbolSize:4,showSymbol:true,
        connectNulls:false,lineStyle:{color:colours[i],type:patterns[i],width:2},itemStyle:{color:colours[i]}})),
    }, {notMerge:true});
  });
</script>
<div class="comparison-chart" bind:this={container} aria-hidden="true"></div>
<style>.comparison-chart { width:100%; min-width:0; height:250px; }</style>
