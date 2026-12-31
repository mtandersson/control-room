import * as echarts from 'echarts/core';
import type { EChartsType } from 'echarts/core';

/** A chart follows the size of its own container, including a resized drawer.
 * Disconnect before disposing; ignore any already queued observer callback. */
export function watchChart(container: Element, chart: Pick<EChartsType,'resize'|'dispose'>, afterResize?: () => void): () => void {
  let active = true;
  const observer = new ResizeObserver(() => {
    if (!active) return;
    chart.resize();
    afterResize?.();
  });
  observer.observe(container);
  return () => {
    if (!active) return;
    active = false;
    observer.disconnect();
    chart.dispose();
  };
}

/** All dashboard ECharts charts use SVG. The caller registers its own chart
 * modules and can register interaction handlers on the new instance. */
export function mountSvgChart(container: HTMLDivElement, ready: (chart: EChartsType) => void, afterResize?: () => void): () => void {
  const instance = echarts.init(container, undefined, { renderer: 'svg' });
  ready(instance);
  return watchChart(container, instance, afterResize);
}
