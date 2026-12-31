// The types of the server's answers, generated from the Rust code by `just types`.
// Do not edit: change the struct in src/ instead.

/**
 * Which capacity measure a border has. They are not comparable.
 */
export type CapacityKind = "nordic" | "core" | "ntc" | "offered";

/**
 * An answer that is worth asking for again.
 */
export type Changed = "europe" | "sweden";

/**
 * Information reviewed as safe for publication, never derived from provider
 * responses. Supply the published licence/terms and any required attribution.
 */
export type Credit = { attribution: string, terms: string, source: string, };

export type Cursor = { key: number | string | null, series_id: number, start_s: number, };

export type EuropeBorder = { 
/**
 * Receiving minus sending price in EUR/MWh at the flow timestamp.
 */
price_spread: number | null, a: string, b: string, flow: FlowReading | null, flow_status: Status, capacity_kind: CapacityKind | null, capacity_now: Maximum | null, capacity_at_flow: Maximum | null, };

export type EuropeSnapshot = { mode: 'private-live-europe', generated_at: string, 
/**
 * When to ask again, in milliseconds from now.
 */
next_change_ms: number, 
/**
 * The earlier time that was asked for.
 */
at: string | null, progress: Progress, zones: Array<EuropeZone>, borders: Array<EuropeBorder>, 
/**
 * Day-ahead prices of the zone named in the request.
 */
series_zone: string | null, 
/**
 * Set where the series is not the day-ahead price from ENTSO-E. It can
 * differ from the zone's `source`, which is that of the shown price.
 * Values that only fill in name their own source.
 */
series_source?: string, series: Array<LivePoint>, 
/**
 * Flows on every border of that zone, also those without values.
 */
flow_series: Array<FlowSeries>, sources: Array<Credit>, rates: Array<ExchangeRate>, };

export type EuropeZone = { id: string, label: string, longitude: number, latitude: number, status: Status, 
/**
 * The delivery interval that is running now.
 */
price: Interval | null, 
/**
 * Set where the price is not the day-ahead price from ENTSO-E.
 */
source?: string, 
/**
 * Which measure it is and how it was converted to EUR.
 */
note?: string, };

/**
 * The latest exchange rate of a currency that prices are converted from.
 */
export type ExchangeRate = { currency: string, per_euro: number, date: string, status: Status, source: Credit, };

export type FlowReading = { at: string, mw: number, 
/**
 * Set for a grid operator's own reading; the others are from ENTSO-E.
 */
source?: string, };

/**
 * Positive is `a` → `b`.
 */
export type FlowSeries = { a: string, b: string, points: Array<Interval>, };

export type Frequency = { mode: 'private-live-frequency', generated_at: string, 
/**
 * When to ask again, in milliseconds from now.
 */
next_change_ms: number, areas: Array<FrequencyArea>, sources: Array<Credit>, };

export type FrequencyArea = { 
/**
 * Synchronous area code.
 */
id: string, status: Status, latest: FrequencySample | null, samples: Array<FrequencySample>, };

export type FrequencySample = { at: string, hz: number, };

export type Interval = { start: string, end: string, value: number, };

/**
 * A connection that is published apart from its zones, and is part of the flow
 * between them.
 */
export type LiveLink = { name: string, a: string, b: string, capacity_now: Maximum | null, };

/**
 * A value in a series.
 */
export type LivePoint = { 
/**
 * Set where it is not from the source of the series.
 */
source?: string, start: string, end: string, value: number, };

export type LiveSeries = { status: Status, source: string | null, points: Array<LivePoint>, };

/**
 * Sweden in more detail than the map has.
 */
export type LiveSnapshot = { mode: 'private-live', generated_at: string, 
/**
 * When to ask again, in milliseconds from now.
 */
next_change_ms: number, 
/**
 * Something has not been read for the first time yet.
 */
refreshing: boolean, zones: Array<LiveZone>, flow_status: Status, 
/**
 * Absent when no Fingrid key is configured.
 */
fingrid_status: Status | null, energinet_status: Status, capacity_status: Status, links: Array<LiveLink>, 
/**
 * Settled daily consumption per zone, in SE1–SE4 order.
 */
settlement: Array<Settlement>, monthly_status: Status, monthly_use: MonthlyUse | null, sources: Array<Credit>, };

export type LiveZone = { id: string, price: LiveSeries, load: LiveSeries, };

/**
 * Maximum exchange. Not simultaneously achievable across borders and not
 * additive.
 */
export type Maximum = { 
/**
 * The time the values apply to.
 */
at: string, a_to_b: number | null, b_to_a: number | null, };

export type Mix = { mode: 'private-live-mix', generated_at: string, zone: string, level: MixLevel, 
/**
 * What can be asked for with this zone.
 */
levels: Array<MixLevel>, 
/**
 * Eurostat country code.
 */
country: string, status: Status, fetched_at: string | null, 
/**
 * Whole months only, oldest first.
 */
months: Array<MixMonth>, source: MixSource | null, };

export type MixLevel = "zone" | "country";

export type MixMonth = { 
/**
 * `YYYY-MM`, a calendar month in the area's own statistics.
 */
month: string, 
/**
 * The source marks at least one value as estimated or provisional.
 */
estimated: boolean, 
/**
 * Per type. A type the source does not report is left out, never zero.
 */
gwh: { [key in string]: number }, };

export type MixSource = { provider: string, attribution: string, terms: string, source: string, };

/**
 * Statistics Sweden table TAB78, total use (`Användning`) per bidding zone.
 */
export type MonthlyUse = { 
/**
 * `YYYYMmm`, oldest first.
 */
months: Array<string>, 
/**
 * GWh per zone SE1–SE4, aligned with `months`; `None` is unpublished.
 */
gwh: [Array<number | null>, Array<number | null>, Array<number | null>, Array<number | null>], };

/**
 * Series, start, end, value, whether it is estimated and when it was stored.
 * The times are Unix seconds. The last three are null where nothing is stored.
 */
export type Observation = [number, number, number, number | null, number | null, number | null];

export type PartialFrom = { 
/**
 * The first of those values.
 */
from: string, 
/**
 * Who they leave out. Empty when they are all there is.
 */
missing: Array<string>, };

export type Production = { mode: 'private-live-production', generated_at: string, 
/**
 * When to ask again, in milliseconds from now.
 */
next_change_ms: number, zone: string, generation_name: string, 
/**
 * What to know of the figures.
 */
generation_note: string | null, generation_status: Status, generation_fetched_at: string | null, 
/**
 * Actual generation per type; types may end at different times.
 */
generation: Array<TypeSeries>, consumption_status: Status, 
/**
 * `load`, and what storage took in per type, which `load` leaves out.
 */
consumption: Array<TypeSeries>, settled_status: Status, 
/**
 * Settled net production per type and complete day; trails by days.
 */
settled: Array<ProductionDay>, sources: Array<Credit>, };

/**
 * Energy of one complete market day.
 */
export type ProductionDay = { date: string, type: string, gwh: number, };

/**
 * How far the collection has come, counted in reads.
 */
export type Progress = { keyed: boolean, read: number, failed: number, total: number, };

export type SettledDay = { date: string, gwh: number, };

export type Settlement = { id: string, status: Status, days: Array<SettledDay>, };

/**
 * What there is to show of something.
 */
export type Status = "ok" | "stale" | "pending" | "unavailable" | "none";

export type StoredPage = { rows: Array<Observation>, 
/**
 * Where the next page begins.
 */
next: Cursor | null, };

export type StoredSeries = { id: number, measure: string, area_kind: string, area: string, 
/**
 * Empty unless it is between two areas.
 */
to_area: string, variant: string, source: string, unit: string, };

/**
 * What is stored of the chosen series in a window of time.
 */
export type StoredSummary = { 
/**
 * Seconds with a value, summed over the series.
 */
covered: number, count: number, 
/**
 * Empty where there are too many to draw.
 */
points: Array<Observation>, };

export type Trend = { mode: 'private-live-trend', zone: string, price: TrendSeries, load: TrendSeries, };

export type TrendDay = { date: string, 
/**
 * Of the values there are, weighted by their length.
 */
mean: number, min: number, max: number, 
/**
 * Some of the day has no value.
 */
partial: boolean, 
/**
 * Who the day's figures leave out.
 */
missing?: string, };

export type TrendSeries = { status: Status, 
/**
 * Oldest first; a day without any value is left out.
 */
days: Array<TrendDay>, sources: Array<Credit>, 
/**
 * What to know of the figures.
 */
note: string | null, 
/**
 * Set where the prices are converted to EUR.
 */
rate_source: Credit | null, };

/**
 * One type's values from the sources chosen for them.
 */
export type TypeSeries = { type: string, 
/**
 * Average power in MW.
 */
points: Array<Interval>, 
/**
 * Set where some of them are from a second source or lack someone.
 */
partial?: PartialFrom, };

export type Usual = { mode: 'private-live-usual', 
/**
 * When to ask again, in milliseconds from now.
 */
next_change_ms: number, zone: string, 
/**
 * Earlier years are being read, so there may soon be more.
 */
reading: boolean, types: Array<UsualType>, source: Credit | null, };

/**
 * MW. Nine days in ten were between `low` and `high`.
 */
export type UsualHour = { start: string, low: number, normal: number, high: number, };

export type UsualType = { type: string, 
/**
 * Those that `/api/v1/live/production` can have values for. Empty if there
 * is too little to tell what is usual.
 */
hours: Array<UsualHour>, 
/**
 * The end of the last value, for a type that the source has stopped
 * reporting.
 */
silent_since: string | null, };

export type ZoneAnchor = { id: string, label: string, longitude: number, latitude: number, };
