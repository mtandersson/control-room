import { untrack } from 'svelte';
import { shortZone } from './price-scale';
import { pastFrames } from './past-frames';
import { netImport } from './balance';
import type { Frequency, Production } from './live-power';
import { expired, withEurope, zoneConnections } from './europe-model';
import type { EuropeSnapshot } from './europe-model';
import { QUARTER, getJson } from './model';
import { liveMap, geometryZone } from './live-model';
import type { LiveSnapshot, ZoneAnchor } from './live-model';
import { readings } from './live-text';

const POLL_MS = 60_000;
const HOUR = 3_600_000;
export const KEPT_HOURS = 7 * 24;
type Timer = ReturnType<typeof setTimeout>;
const priced = (frame: EuropeSnapshot|null, zone: string) => (frame && frame.series_zone === zone ? frame.series : [])
  .map(p => ({ ...p, unit: 'EUR/MWh', source: frame?.series_source ?? 'entsoe', quality: 'reported' }));

/** Everything the live views read from the server, for one chosen zone and hour.
 * Create it while a component is set up, and call `start` when it is mounted. */
export class LiveData {
  zone = $state('SE3');
  now = $state(Date.now());
  snapshot = $state<LiveSnapshot|null>(null);
  error = $state('');
  anchors = $state<ZoneAnchor[]>([]);
  mapError = $state(false);
  europe = $state<EuropeSnapshot|null>(null);
  europeError = $state('');
  frequency = $state<Frequency|null>(null);
  production = $state<Production|null>(null);
  productionError = $state('');
  // The earlier hour asked for; null follows the present.
  chosen = $state<number|null>(null);
  past = $state<EuropeSnapshot|null>(null);
  pastError = $state('');

  #onMap: () => boolean;
  #watching: () => boolean;
  #europeRequest = new AbortController();
  #europeTimer: Timer|undefined;

  /** The zone as the map and the Europe overview name it. */
  zoneId = $derived(geometryZone(this.zone));
  zoneLabel = $derived(this.anchors.find(a => a.id === this.zoneId)?.label ?? this.zone);
  selected = $derived(this.snapshot?.zones.find(z => z.id === this.zone));
  mapData = $derived(withEurope(liveMap(this.anchors, this.snapshot, this.now), this.europe, this.now));

  // Zones outside Sweden are described by the Europe overview.
  #abroadZone = $derived(this.snapshot && !this.snapshot.zones.some(z => z.id === this.zone) ? this.europe?.zones.find(z => z.id === this.zoneId) ?? null : null);
  abroad = $derived(this.#abroadZone && expired(this.#abroadZone, this.now) ? { ...this.#abroadZone, price: null } : this.#abroadZone);
  abroadBorders = $derived(this.abroad && this.europe ? zoneConnections(this.europe, this.mapData, this.abroad.id) : []);
  // Never chart the previous zone's prices while the next ones are on the way.
  abroadSeries = $derived(priced(this.europe, this.zoneId));

  // Earlier hours are shown on the map only.
  when = $derived.by(() => this.#onMap() ? this.chosen : null);
  #hourNow = $derived(Math.floor(this.now / HOUR) * HOUR);
  hoursBack = $derived(this.chosen === null ? 0 : Math.min(KEPT_HOURS, Math.round((this.#hourNow - this.chosen) / HOUR)));
  loading = $derived(this.when !== null && !this.pastError && (!this.past?.at || Date.parse(this.past.at) !== this.when || this.past.series_zone !== this.zoneId));
  // While the next hour is on its way the last loaded one stays on the map, so
  // that dragging the slider does not blank it. `drawnAt` labels what is drawn.
  drawnAt = $derived(this.when === null ? this.now : this.past?.at ? Date.parse(this.past.at) : this.pastError ? this.when : this.now);
  shown = $derived(this.when === null || !this.past && !this.pastError ? this.mapData : withEurope(liveMap(this.anchors, null, this.drawnAt), this.past));
  // The panel and link card say "then", so they show nothing until an earlier
  // hour is in, even while the map still draws the present.
  read = $derived(this.when !== null && !this.past ? withEurope(liveMap(this.anchors, null, this.when), null) : this.shown);

  zonePrice = $derived(this.read.zones.find(z => z.id === this.zoneId)?.price?.value ?? null);
  zoneFlows = $derived(this.read.borders.filter(b => b.flow.value !== null && (b.a === this.zoneId || b.b === this.zoneId))
    .sort((x, y) => Math.abs(y.flow.value!) - Math.abs(x.flow.value!)));
  dayReadings = $derived(this.when !== null ? priced(this.past, this.zoneId)
    : this.abroad ? this.abroadSeries : this.selected ? readings(this.selected.price, 'EUR/MWh') : []);
  // The overview that the shown flows come from. Without it only the Swedish
  // zones have all of their connections, and other zones get no sum.
  #overview = $derived(this.when === null ? this.europe : this.past);
  net = $derived(this.#overview || this.when === null && this.selected ? netImport(this.zoneId, this.zoneFlows) : null);
  // Connections that the sum leaves out, since nothing recent is known.
  unread = $derived((this.#overview?.borders ?? []).filter(b => b.a === this.zoneId || b.b === this.zoneId).map(b => b.a === this.zoneId ? b.b : b.a)
    .filter(other => !this.zoneFlows.some(b => b.a === other || b.b === other)).map(shortZone));
  // Never the previous zone's flows, and not before all of its borders are read:
  // a half-read zone would show a false difference.
  flowSeries = $derived(this.europe && this.europe.series_zone === this.zoneId
    && !this.europe.borders.some(b => b.flow_status === 'pending' && (b.a === this.zoneId || b.b === this.zoneId)) ? this.europe.flow_series : null);

  /** `onMap`: the map is the open view. `watching`: someone looks at the zone. */
  constructor(onMap: () => boolean, watching: () => boolean) {
    this.#onMap = onMap;
    this.#watching = watching;
    // The oldest hour moves with the clock.
    $effect(() => { const oldest = this.#hourNow - KEPT_HOURS * HOUR; if (this.chosen !== null && this.chosen < oldest) this.chosen = oldest; });
    const frames = pastFrames<EuropeSnapshot>(
      ({ at, zone }, signal) => getJson<EuropeSnapshot>('/api/v1/live/europe', { zone, at: new Date(at).toISOString() }, signal),
      (frame, failed) => { this.past = frame; this.pastError = failed ? 'No data for this time.' : ''; },
      () => this.#hourNow, { filling: 5000, settled: POLL_MS });
    $effect(() => {
      const at = this.when, zone = this.zoneId;
      this.pastError = '';
      if (at === null) { frames.stop(); this.past = null; return; }
      untrack(() => frames.want({ at, zone }));
    });
    $effect(() => () => frames.stop());
    // Read production only for a zone someone is looking at.
    const watched = $derived(this.#watching() ? this.zoneId : null);
    $effect(() => {
      const zone = watched;
      this.production = null; this.productionError = '';
      if (zone) return this.#pollProduction(zone);
    });
  }

  goBack(hours: number) { this.chosen = hours > 0 ? this.#hourNow - Math.min(KEPT_HOURS, hours) * HOUR : null; }

  /** The share of capacity used between two zones, in percent. */
  shareOf(a: string, b: string) {
    const pair = [geometryZone(a), geometryZone(b)].sort().join();
    return this.mapData.borders.find(m => [m.a, m.b].sort().join() === pair)?.capacity?.share;
  }

  /** Reads the Europe overview again at once, as for a newly chosen zone. */
  readEurope = async () => {
    clearTimeout(this.#europeTimer); this.#europeRequest.abort();
    const active = this.#europeRequest = new AbortController();
    try {
      const result = await getJson<EuropeSnapshot>('/api/v1/live/europe', { zone: this.zoneId }, active.signal);
      if (result.mode !== 'private-live-europe') throw new Error('Unexpected mode.');
      this.europe = result; this.europeError = '';
    } catch (failure) {
      if (active.signal.aborted) return;
      this.europeError = failure instanceof Error ? failure.message : 'Data unavailable.';
    }
    // Faster while the server is still filling its cache.
    this.#europeTimer = setTimeout(this.readEurope, this.europe && this.europe.progress.read < this.europe.progress.total ? 5000 : POLL_MS);
  };

  /** Starts reading and returns what stops it. */
  start() {
    const request = new AbortController(), { signal } = request;
    let zonesTimer: Timer, frequencyTimer: Timer, swedenTimer: Timer;
    const readFrequency = async () => {
      try { this.frequency = await getJson<Frequency>('/api/v1/live/frequency', {}, signal); }
      catch {
        if (signal.aborted) return;
        if (this.frequency) this.frequency = { areas: this.frequency.areas.map(a => ({ ...a, status: 'stale' })) };
      }
      frequencyTimer = setTimeout(readFrequency, POLL_MS);
    };
    const readZones = async () => {
      try { this.anchors = await getJson<ZoneAnchor[]>('/api/v1/zones', {}, signal); this.mapError = false; }
      catch {
        if (signal.aborted) return;
        this.mapError = true; zonesTimer = setTimeout(readZones, POLL_MS);
      }
    };
    const readSweden = async () => {
      try {
        const result = await getJson<LiveSnapshot>('/api/v1/live/se', {}, signal);
        if (result.mode !== 'private-live') throw new Error('Unexpected mode.');
        this.snapshot = result; this.error = '';
      } catch (failure) {
        if (signal.aborted) return;
        this.error = failure instanceof Error ? failure.message : 'Data unavailable.';
      }
      this.now = Date.now();
      swedenTimer = setTimeout(readSweden, this.snapshot?.refreshing ? 2000 : POLL_MS);
    };
    void readFrequency(); void this.readEurope(); void readZones(); void readSweden();
    // A new delivery interval must show even when no poll has finished.
    const quarter = setInterval(() => { if (Math.floor(Date.now() / QUARTER) !== Math.floor(this.now / QUARTER)) { this.now = Date.now(); void this.readEurope(); } }, 5000);
    return () => {
      request.abort(); this.#europeRequest.abort();
      clearInterval(quarter); clearTimeout(zonesTimer); clearTimeout(frequencyTimer); clearTimeout(swedenTimer); clearTimeout(this.#europeTimer);
    };
  }

  #pollProduction(zone: string) {
    const request = new AbortController(), { signal } = request;
    let timer: Timer;
    const read = async () => {
      try {
        this.production = await getJson<Production>('/api/v1/live/production', { zone }, signal);
        this.productionError = '';
      } catch {
        if (signal.aborted) return;
        this.productionError = 'Production is unavailable for this zone.';
        if (this.production) this.production = { ...this.production, generation_status: 'stale' };
      }
      timer = setTimeout(read, 5 * POLL_MS);
    };
    void read();
    return () => { request.abort(); clearTimeout(timer); };
  }
}
