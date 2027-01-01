/** Colours of the live view that cannot come from CSS: the map layers and the
 * charts. Text and panels take theirs from live.css. */
export type Theme = {
  dark: boolean; sea: string; noPrice: string; edge: string; selected: string;
  prices: string[]; arrow: string; warn: string; full: string; casing: string;
  missing: string; axis: string; grid: string; ink: string;
  /** Production mix, see GROUPS in mix-model.ts. */
  mix: Record<'nuclear'|'hydro'|'burned'|'wind'|'solar'|'other', string>;
};
export const DARK: Theme = {
  dark: true, sea: '#0a1826', noPrice: '#243342', edge: '#a3bccd', selected: '#e4edf4',
  prices: ['#1f4e73', '#2e6a90', '#4d8299', '#7d7350', '#9c6232', '#943a2a'],
  arrow: '#dcefff', warn: '#ffb347', full: '#ff6464', casing: '#08121d',
  missing: '#91a5b7', axis: '#a9bfcd', grid: '#263a48', ink: '#e4edf4',
  mix: { nuclear: '#e24d8b', hydro: '#338ced', burned: '#e76624', wind: '#00a888', solar: '#d28e05', other: '#7d8f9d' },
};
export const LIGHT: Theme = {
  dark: false, sea: '#cfe0ef', noPrice: '#d8dde2', edge: '#8a9bab', selected: '#14202b',
  prices: ['#93bfe0', '#b7d6ea', '#d9e8ee', '#f6e6b4', '#f4ba77', '#e48a6c'],
  arrow: '#143d66', warn: '#b35900', full: '#c0101f', casing: '#ffffff',
  missing: '#5d7080', axis: '#52677a', grid: '#dde5ec', ink: '#14202b',
  mix: { nuclear: '#ee7fac', hydro: '#257de0', burned: '#f47230', wind: '#00b894', solar: '#f2a600', other: '#8b9aa6' },
};
/** The header button's choice; null follows the device, until a first press. */
export type ThemeMode = 'light'|'dark'|null;
export const themeFor = (mode: ThemeMode, system: Theme) => mode === null ? system : mode === 'light' ? LIGHT : DARK;
const QUERY = '(prefers-color-scheme: light)';
/** Initial device preference is synchronous, including the first render. */
export const systemTheme = () => window.matchMedia(QUERY).matches ? LIGHT : DARK;
/** The blocking bootstrap in index.html validates the timestamp and chooses
 * the first-paint palette before this module can run. */
export function initialThemeMode(): ThemeMode {
  const mode = document.documentElement.dataset.startThemeMode;
  return mode === 'light' || mode === 'dark' ? mode : null;
}
/** Follows the system setting, including a change while the page is open. */
export function watchTheme(apply: (theme: Theme) => void): () => void {
  const media = window.matchMedia(QUERY);
  const update = () => apply(media.matches ? LIGHT : DARK);
  media.addEventListener('change', update); update();
  return () => media.removeEventListener('change', update);
}
