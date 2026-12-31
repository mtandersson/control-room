/** Shapes of the private production and frequency routes. */
type TypeSeries = { type: string; points: { start: string; end: string; value: number }[] };
/** `consumption` holds `load`, and what storage took in, which load leaves out. */
export type Production = { next_change_ms: number; zone: string; generation_status: string; generation: TypeSeries[]; consumption_status: string; consumption: TypeSeries[] };
export type Frequency = { next_change_ms: number; areas: { id: string; status: string; latest: { at: string; hz: number }|null; samples: { at: string; hz: number }[] }[] };
const NAMES: Record<string, string> = {
  nuclear: 'Nuclear', hydro_water_reservoir: 'Hydro', hydro_run_of_river: 'Run of river', hydro_pumped_storage: 'Pumped hydro',
  wind_onshore: 'Wind', wind_offshore: 'Offshore wind', solar: 'Solar', fossil_gas: 'Gas', fossil_hard_coal: 'Hard coal',
  fossil_brown_coal_lignite: 'Lignite', fossil_oil: 'Oil', energy_storage: 'Batteries', biomass: 'Biomass', waste: 'Waste', geothermal: 'Geothermal', other: 'Other',
};
export const typeName = (type: string) => NAMES[type] ?? type.replaceAll('_', ' ').replace(/^./, c => c.toUpperCase());
/** The newest value of each type, largest first. Types are not all reported for
 * the same quarter, so the oldest of those times is given with the total. */
export function latestMix(production: Production) {
  const rows = production.generation.flatMap(g => {
    const last = g.points.at(-1);
    return last ? [{ type: g.type, name: typeName(g.type), mw: last.value, at: last.start }] : [];
  }).sort((a, b) => b.mw - a.mw);
  return { rows, total: rows.reduce((sum, r) => sum + r.mw, 0), from: rows.map(r => r.at).sort()[0] ?? null };
}
