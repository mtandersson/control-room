/** Colours of the live view that cannot come from CSS: the map layers and the
 * charts. Text and panels take theirs from live.css. */
export type Theme = {
  dark: boolean; sea: string; noPrice: string; edge: string; selected: string;
  prices: string[]; arrow: string; warn: string; full: string; casing: string;
  missing: string; axis: string; grid: string; ink: string;
};
export const DARK: Theme = {
  dark: true, sea: '#0a1826', noPrice: '#243342', edge: '#51697c', selected: '#e4edf4',
  prices: ['#1f4e73', '#2e6a90', '#4d8299', '#7d7350', '#9c6232', '#943a2a'],
  arrow: '#dcefff', warn: '#ffb347', full: '#ff6464', casing: '#08121d',
  missing: '#91a5b7', axis: '#a9bfcd', grid: '#263a48', ink: '#e4edf4',
};
export const LIGHT: Theme = {
  dark: false, sea: '#cfe0ef', noPrice: '#d8dde2', edge: '#8a9bab', selected: '#14202b',
  prices: ['#93bfe0', '#b7d6ea', '#d9e8ee', '#f6e6b4', '#f4ba77', '#e48a6c'],
  arrow: '#143d66', warn: '#b35900', full: '#c0101f', casing: '#ffffff',
  missing: '#5d7080', axis: '#52677a', grid: '#dde5ec', ink: '#14202b',
};
const QUERY = '(prefers-color-scheme: light)';
/** Follows the system setting, including a change while the page is open. */
export function watchTheme(apply: (theme: Theme) => void): () => void {
  const media = window.matchMedia(QUERY);
  const update = () => apply(media.matches ? LIGHT : DARK);
  media.addEventListener('change', update); update();
  return () => media.removeEventListener('change', update);
}
