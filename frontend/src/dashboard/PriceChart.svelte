<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { mountSvgChart } from './chart-lifecycle';
  import * as echarts from 'echarts/core';
  import { CustomChart, LineChart } from 'echarts/charts';
  import { GridComponent, MarkLineComponent, TooltipComponent } from 'echarts/components';
  import { SVGRenderer } from 'echarts/renderers';
  import type { EChartsType } from 'echarts/core';
  import type { CustomSeriesOption, DefaultLabelFormatterCallbackParams } from 'echarts';
  import type { Reading } from './model';
  import type { NormalBand } from './link-model';
  import { chartTick, formatDay, formatValue, iso, stepPoints } from './model';
  const dayOf = (ms: number) => formatDay(iso(ms));
  const finite = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value);
  echarts.use([CustomChart, LineChart, GridComponent, MarkLineComponent, TooltipComponent, SVGRenderer]);
  let {
    readings,
    from,
    to,
    reference,
    referenceLabel = 'Now',
    colorFor,
    ink,
    height = 230,
    dates = false,
    zeroLine = false,
    normalBands = [],
    describe,
    onReady,
  }: {
    readings: Reading[];
    from: string;
    to: string;
    reference: string;
    referenceLabel?: string;
    colorFor?: (value: number) => string;
    ink?: { axis: string; grid: string };
    height?: number;
    /** Axis and tooltip name days, not clock times. */ dates?: boolean;
    zeroLine?: boolean;
    normalBands?: NormalBand[];
    describe?: (reading: Reading) => string;
    onReady?: (chart: EChartsType) => void;
  } = $props();
  let container: HTMLDivElement;
  let chart = $state<EChartsType | null>(null);
  onMount(() =>
    mountSvgChart(container, (instance) => {
      chart = instance;
      onReady?.(instance);
    }),
  );
  // A new historical hour can contain the very same day of prices. Avoid
  // replacing the histogram for an equal series or a reference-line change.
  // Include its rendered colours, since the map's relative scale may change.
  let picture = $derived(
    JSON.stringify([
      from,
      to,
      dates,
      ink?.axis,
      ink?.grid,
      !!colorFor,
      normalBands,
      readings.map((r) => [
        r.start,
        r.end,
        r.value,
        r.value === null ? null : colorFor?.(r.value),
        describe?.(r),
      ]),
    ]),
  );
  let marker = $derived(JSON.stringify([reference, referenceLabel, zeroLine, from, to, ink?.axis]));
  let previous: EChartsType | null = null,
    previousPicture = '',
    previousMarker = '';
  $effect(() => {
    const instance = chart,
      nextPicture = picture,
      nextMarker = marker;
    if (!instance) return;
    untrack(() => {
      const referenceInstant = Date.parse(reference);
      const fromInstant = Date.parse(from),
        toInstant = Date.parse(to);
      const marks = [
        ...(referenceInstant >= fromInstant && referenceInstant <= toInstant
          ? [
              {
                name: referenceLabel,
                xAxis: referenceInstant,
                lineStyle: { color: ink ? ink.axis : '#f4d28e' },
                label: { formatter: referenceLabel },
              },
            ]
          : []),
        ...(zeroLine
          ? [
              {
                name: 'Zero',
                yAxis: 0,
                lineStyle: { color: ink?.axis ?? '#a3bbc9' },
                label: { formatter: '' },
              },
            ]
          : []),
      ];
      const markLine = {
        silent: true,
        symbol: 'none',
        label: { color: ink ? ink.axis : '#f4d28e' },
        data: marks,
      };
      if (previous === instance && previousPicture === nextPicture) {
        if (previousMarker !== nextMarker) instance.setOption({ series: [{ id: 'readings', markLine }] });
      } else
        instance.setOption(
          {
            animation: false,
            grid: { top: 24, left: 44, right: 12, bottom: 42 },
            textStyle: { fontFamily: 'system-ui, sans-serif', color: ink?.axis ?? '#b2c4d2' },
            tooltip: {
              trigger: colorFor ? 'item' : 'axis',
              renderMode: 'richText',
              backgroundColor: '#14283a',
              textStyle: { color: '#eaf2f8' },
              confine: true,
            },
            xAxis: {
              type: 'time',
              min: fromInstant,
              max: toInstant,
              splitNumber: 3,
              axisLabel: {
                color: ink?.axis ?? '#a3bbc9',
                hideOverlap: true,
                fontSize: 10,
                formatter: dates ? dayOf : chartTick,
              },
            },
            yAxis: {
              type: 'value',
              axisLabel: { fontSize: 10, color: ink?.axis ?? '#a3bbc9' },
              splitLine: { lineStyle: { color: ink?.grid ?? '#263a48' } },
            },
            series: [
              ...(normalBands.length
                ? [
                    {
                      id: 'normal-flow',
                      type: 'custom' as const,
                      silent: true,
                      z: 1,
                      tooltip: { show: false },
                      data: normalBands.map((r) => [
                        Date.parse(r.start),
                        Date.parse(r.end),
                        r.low,
                        r.normal,
                        r.high,
                        r.confidence === 'preliminary' ? 1 : 0,
                        r.q25 ?? r.normal,
                        r.q75 ?? r.normal,
                        r.q25 !== undefined && r.q75 !== undefined ? 1 : 0,
                      ]),
                      encode: { x: [0, 1], y: [2, 3, 4], tooltip: [] },
                      renderItem: ((_, api) => {
                        const start = api.value(0),
                          end = api.value(1),
                          low = api.value(2),
                          median = api.value(3),
                          high = api.value(4);
                        const preliminary = api.value(5) === 1;
                        const q25 = api.value(6),
                          q75 = api.value(7);
                        const hasInner = api.value(8) === 1;
                        if (
                          !finite(start) ||
                          !finite(end) ||
                          !finite(low) ||
                          !finite(median) ||
                          !finite(high) ||
                          end <= fromInstant ||
                          start >= toInstant
                        )
                          return;
                        const [x0, yHigh] = api.coord([Math.max(start, fromInstant), high]),
                          [x1, yLow] = api.coord([Math.min(end, toInstant), low]),
                          [, yMedian] = api.coord([start, median]);
                        if (![x0, x1, yHigh, yLow, yMedian].every(finite)) return;
                        const [, yQ25] = api.coord([start, q25]),
                          [, yQ75] = api.coord([start, q75]);
                        const color = ink?.axis ?? '#a3bbc9';
                        return {
                          type: 'group',
                          children: [
                            {
                              type: 'rect',
                              shape: {
                                x: x0,
                                y: yHigh,
                                width: Math.max(0, x1 - x0),
                                height: Math.max(0, yLow - yHigh),
                              },
                              style: { fill: color, opacity: preliminary ? 0.035 : 0.06 },
                            },
                            ...(hasInner && finite(yQ25) && finite(yQ75)
                              ? [
                                  {
                                    type: 'rect' as const,
                                    shape: {
                                      x: x0,
                                      y: yQ75,
                                      width: Math.max(0, x1 - x0),
                                      height: Math.max(0, yQ25 - yQ75),
                                    },
                                    style: { fill: color, opacity: preliminary ? 0.12 : 0.24 },
                                  },
                                ]
                              : []),
                            {
                              type: 'line',
                              shape: { x1: x0, y1: yMedian, x2: x1, y2: yMedian },
                              style: {
                                stroke: color,
                                opacity: preliminary ? 0.4 : 0.55,
                                lineWidth: 1,
                                lineDash: preliminary ? [1, 3] : [3, 3],
                              },
                            },
                          ],
                        };
                      }) satisfies NonNullable<CustomSeriesOption['renderItem']>,
                    },
                  ]
                : []),
              colorFor
                ? // One bar per delivery interval, coloured by its own price.
                  {
                    id: 'readings',
                    type: 'custom',
                    markLine,
                    tooltip: {
                      formatter: (p: DefaultLabelFormatterCallbackParams) => {
                        if (!Array.isArray(p.value)) return '';
                        const [start, value, , description]: unknown[] = p.value;
                        if (!finite(start) || !finite(value) || !Number.isFinite(new Date(start).getTime()))
                          return '';
                        return typeof description === 'string'
                          ? description
                          : `${dates ? dayOf(start) : chartTick(start).replace('\n', ' ')}\n${formatValue(value)}`;
                      },
                    },
                    data: readings.map((r) =>
                      describe
                        ? [Date.parse(r.start), r.value, Date.parse(r.end), describe(r)]
                        : [Date.parse(r.start), r.value, Date.parse(r.end)],
                    ),
                    encode: { x: [0, 2], y: 1 },
                    renderItem: ((_, api) => {
                      const start = api.value(0),
                        value = api.value(1),
                        end = api.value(2);
                      if (!finite(start) || !finite(value) || !finite(end)) return;
                      if (describe && (end <= fromInstant || start >= toInstant)) return;
                      const [x0, y] = api.coord([describe ? Math.max(start, fromInstant) : start, value]),
                        [x1, zero] = api.coord([describe ? Math.min(end, toInstant) : end, 0]);
                      if (![x0, y, x1, zero].every(finite)) return;
                      return {
                        type: 'rect',
                        shape: {
                          x: x0,
                          y: Math.min(y, zero),
                          width: Math.max(1, x1 - x0 - 0.5),
                          height: Math.max(1.5, Math.abs(zero - y)),
                        },
                        style: { fill: colorFor(value) },
                      };
                    }) satisfies NonNullable<CustomSeriesOption['renderItem']>,
                  }
                : {
                    id: 'readings',
                    type: 'line',
                    z: 3,
                    data: stepPoints(readings),
                    symbol: 'none',
                    connectNulls: false,
                    lineStyle: { color: ink ? ink.axis : '#73e0d1', width: 2 },
                    markLine,
                  },
            ],
          },
          { notMerge: true },
        );
      previous = instance;
      previousPicture = nextPicture;
      previousMarker = nextMarker;
    });
  });
</script>

<div class="chart" bind:this={container} style:height={`${height}px`} aria-hidden="true"></div>

<style>
  .chart {
    width: 100%;
    min-width: 0;
  }
</style>
