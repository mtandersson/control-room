import { dashboardData, reasonOf } from '../api/client';
import {
  getEurope,
  getZones,
  getFrequency,
  getSweden,
  getProduction,
  getUsual,
} from '../api/generated/sdk.gen';
import type {
  EuropeSnapshot,
  Frequency,
  LiveSnapshot,
  Production,
  Usual,
  ZoneAnchor,
} from '../api/generated/types.gen';
import { untrack } from 'svelte';
import { shortZone, zoneDisplayName } from './zone-display';
import { pastFrames } from './past-frames';
import { netImport } from './balance';
import { ENTSOE, europeMap, expired, orderedBorders } from './europe-model';
import { QUARTER } from './model';
import { push } from './push';
import { FALLBACK_MS, repeat } from './repeat';
import { geometryZone } from './live-model';
import { HISTORY_RANGES, oldestTime, rangeFor, type HistoryDays } from './time-route';
export { HISTORY_RANGES } from './time-route';

const HOUR = 3_600_000;
export const KEPT_HOURS = 7 * 24;
export type NormalStatus = 'idle' | 'loading' | 'ready' | 'error';
type Timer = ReturnType<typeof setTimeout>;
const priced = (frame: EuropeSnapshot | null, zone: string) =>
  (frame && frame.series_zone === zone ? frame.series : []).map((p) => ({
    ...p,
    unit: 'EUR/MWh',
    source: p.source ?? frame?.series_source ?? ENTSOE,
    quality: 'reported',
  }));

/** Everything the live views read from the server, for one chosen zone and hour.
 * Create it while a component is set up, and call `start` when it is mounted. */
export class LiveData {
  zone = $state('SE3');
  /** When a link is open, fetch its endpoint's series without changing the remembered area. */
  linkZone = $state<string | null>(null);
  now = $state(Date.now());
  // Sweden in more detail, for the views that show it.
  snapshot = $state<LiveSnapshot | null>(null);
  error = $state('');
  anchors = $state<ZoneAnchor[]>([]);
  mapError = $state(false);
  // Everything on the map, and the chosen zone's prices and flows.
  europe = $state<EuropeSnapshot | null>(null);
  europeError = $state('');
  frequency = $state<Frequency | null>(null);
  frequencyFailed = $state(false);
  production = $state<Production | null>(null);
  productionError = $state('');
  usual = $state<Usual | null>(null);
  normalStatus = $state<NormalStatus>('idle');
  // The earlier hour asked for; null follows the present.
  chosen = $state<number | null>(null);
  areaFuture = $state<number | null>(null);
  future = $derived.by(() => (this.#onArea() ? this.areaFuture : null));
  historyDays = $state<HistoryDays>(7);
  historyHours = $derived(this.historyDays * 24);
  past = $state<EuropeSnapshot | null>(null);
  pastError = $state('');

  #timeView: () => boolean;
  #onArea: () => boolean;
  #watching: () => boolean;
  #europe: ReturnType<typeof repeat> | undefined;

  /** The zone as the map and the Europe overview name it. */
  zoneId = $derived(geometryZone(this.zone));
  seriesZone = $derived(this.linkZone ?? this.zoneId);
  zoneLabel = $derived(zoneDisplayName(this.zoneId));
  mapData = $derived(europeMap(this.anchors, this.europe, this.now));

  // The chosen zone now, as the lists and charts show it.
  #place = $derived(this.europe?.zones.find((z) => z.id === this.zoneId) ?? null);
  place = $derived(
    this.#place && expired(this.#place, this.now) ? { ...this.#place, price: null } : this.#place,
  );
  connections = $derived(orderedBorders(this.europe?.borders ?? [], this.zoneId));
  // Never chart the previous zone's prices while the next ones are on the way.
  series = $derived(priced(this.europe, this.zoneId));
  /** Only for a Swedish zone. */
  swedish = $derived(this.snapshot?.zones.find((z) => z.id === this.zone));

  // The map and Areas share the same historical selection. Published future
  // prices belong to Areas only; the map can never show future physical flow.
  when = $derived.by(() => (this.#timeView() && this.future === null ? this.chosen : null));
  #hourNow = $derived(Math.floor(this.now / HOUR) * HOUR);
  hoursBack = $derived(
    this.chosen === null
      ? 0
      : Math.max(0, Math.min(this.historyHours, Math.round((this.#hourNow - this.chosen) / HOUR))),
  );
  historicalFrame = $derived(
    this.when !== null &&
      this.past?.at &&
      Date.parse(this.past.at) === this.when &&
      this.past.series_zone === this.seriesZone
      ? this.past
      : null,
  );
  loading = $derived(this.when !== null && !this.pastError && !this.historicalFrame);
  // While the next hour is on its way the last loaded one stays on the map, so
  // that dragging the slider does not blank it. `drawnAt` labels what is drawn.
  drawnAt = $derived(
    this.when === null
      ? this.now
      : this.past?.at
        ? Date.parse(this.past.at)
        : this.pastError
          ? this.when
          : this.now,
  );
  shown = $derived(
    this.when === null || (!this.past && !this.pastError) ? this.mapData : europeMap(this.anchors, this.past),
  );
  // The panel and link card say "then", so they show nothing until an earlier
  // hour is in, even while the map still draws the present.
  read = $derived(this.when !== null && !this.past ? europeMap(this.anchors, null) : this.shown);

  zonePrice = $derived(this.read.zones.find((z) => z.id === this.zoneId)?.price?.value ?? null);
  zoneFlows = $derived(
    this.read.borders
      .filter((b) => b.flow.value !== null && (b.a === this.zoneId || b.b === this.zoneId))
      .sort((x, y) => Math.abs(y.flow.value!) - Math.abs(x.flow.value!)),
  );
  dayReadings = $derived(this.when !== null ? priced(this.past, this.zoneId) : this.series);
  net = $derived(netImport(this.zoneId, this.zoneFlows));
  // Connections that the sum leaves out, since nothing recent is known.
  unread = $derived(
    ((this.when === null ? this.europe : this.past)?.borders ?? [])
      .filter((b) => b.a === this.zoneId || b.b === this.zoneId)
      .map((b) => (b.a === this.zoneId ? b.b : b.a))
      .filter((other) => !this.zoneFlows.some((b) => b.a === other || b.b === other))
      .map(shortZone),
  );
  // Never the previous zone's flows, and not before all of its borders are read:
  // a half-read zone would show a false difference.
  flowSeries = $derived(
    this.europe &&
      this.europe.series_zone === this.zoneId &&
      !this.europe.borders.some(
        (b) => b.flow_status === 'pending' && (b.a === this.zoneId || b.b === this.zoneId),
      )
      ? this.europe.flow_series
      : null,
  );

  /** `timeView`: Map or Areas. `watching`: someone looks at the zone. */
  constructor(timeView: () => boolean, watching: () => boolean, onArea: () => boolean = () => false) {
    this.#timeView = timeView;
    this.#onArea = onArea;
    this.#watching = watching;
    // A selected instant remains exact as the rolling map window advances;
    // widen the slider rather than silently substitute a different hour.
    $effect(() => {
      const range = rangeFor(this.chosen, this.now, this.historyDays);
      if (range !== this.historyDays) this.historyDays = range;
    });
    $effect(() => {
      if (this.future !== null && this.future <= this.now) this.selectInstant(this.future);
    });
    const frames = pastFrames<EuropeSnapshot>(
      // Area clicks are explicit reads of stored history; Map keeps its
      // existing near-term gap repair behaviour. Decide when a request
      // starts, not from a reactive view dependency, so changing views
      // with the same exact selection does not request the frame twice.
      ({ at, zone }, signal) =>
        dashboardData(signal, (signal) =>
          getEurope({
            query: { zone, at: new Date(at).toISOString(), stored_only: this.#onArea() ? true : undefined },
            signal,
          }),
        ),
      (frame, failure) => {
        this.past = frame;
        this.pastError = frame ? '' : reasonOf(failure);
      },
      () => this.#hourNow,
      {
        near: (wanted) => !this.#onArea() && wanted.at >= this.#hourNow - KEPT_HOURS * HOUR,
        wait: (wanted, wait) =>
          wanted.at < this.#hourNow - KEPT_HOURS * HOUR
            ? Math.max(wait, 5 * 60_000)
            : this.#onArea()
              ? Math.max(wait, 60_000)
              : wait,
      },
    );
    $effect(() => {
      const at = this.when,
        zone = this.seriesZone;
      this.pastError = '';
      if (at === null) {
        frames.stop();
        this.past = null;
        return;
      }
      untrack(() => frames.want({ at, zone }));
    });
    $effect(() => () => frames.stop());
    // Read production only for a zone someone is looking at.
    const watched = $derived(
      this.#watching() && this.when === null && this.future === null ? this.zoneId : null,
    );
    $effect(() => {
      const zone = watched;
      this.production = null;
      this.productionError = '';
      this.usual = null;
      this.normalStatus = 'idle';
      if (zone) return this.#followProduction(zone);
    });
  }

  canShowRange(days: number) {
    return this.chosen === null || this.chosen >= this.#hourNow - days * 24 * HOUR;
  }
  historyRange(days: number) {
    if (HISTORY_RANGES.some((range) => range === days) && this.canShowRange(days))
      this.historyDays = days as HistoryDays;
  }
  restoreTime(at: number | null, days: HistoryDays) {
    this.chosen = at !== null && at <= this.now ? at : null;
    this.areaFuture = at !== null && at > this.now ? at : null;
    this.historyDays = rangeFor(this.chosen, this.now, days);
  }
  goBack(hours: number) {
    if (hours > 0) this.chosen = this.#hourNow - Math.min(this.historyHours, hours) * HOUR;
    else this.followNow();
  }
  selectInstant(at: number) {
    if (!Number.isFinite(at)) return;
    if (at > this.now) {
      this.areaFuture = at;
      this.chosen = null;
      return;
    }
    this.areaFuture = null;
    // Preserve the actual delivery timestamp, not a bucket mean or a rounded hour.
    const oldest = oldestTime(this.now);
    if (at < oldest) return;
    if (at < this.#hourNow - this.historyHours * HOUR) {
      this.historyDays = rangeFor(at, this.now);
    }
    this.chosen = at;
  }
  followNow() {
    this.areaFuture = null;
    this.chosen = null;
    if (this.europe?.series_zone !== this.seriesZone) this.readEurope();
  }

  /** Reads the map again at once, as for a newly chosen zone. */
  readEurope() {
    this.#europe?.again();
  }

  /** Starts reading and returns what stops it. The server tells when the map or
   * the Swedish figures have changed. Every answer also says when the server
   * expects something new, which goes for the others, and for these while there
   * is no connection. */
  start() {
    const request = new AbortController(),
      { signal } = request;
    let zonesTimer: Timer;
    const readZones = async () => {
      try {
        this.anchors = await dashboardData(signal, (signal) => getZones({ signal }));
        this.mapError = false;
      } catch {
        if (signal.aborted) return;
        this.mapError = true;
        zonesTimer = setTimeout(readZones, FALLBACK_MS);
      }
    };
    void readZones();
    const frequency = repeat(
      async (signal) => {
        this.frequency = await dashboardData(signal, (signal) => getFrequency({ signal }));
        this.frequencyFailed = false;
        return this.frequency.next_change_ms;
      },
      () => {
        this.frequencyFailed = true;
        if (this.frequency)
          this.frequency = {
            ...this.frequency,
            areas: this.frequency.areas.map((a) => ({ ...a, status: 'stale' })),
          };
      },
    );
    let active = true;
    const changes = push(
      (answers) => {
        if (!active) return;
        if (!answers || answers.includes('europe')) europe.changed();
        if (!answers || answers.includes('sweden')) sweden.changed();
      },
      () => {
        if (active) {
          europe.lost();
          sweden.lost();
        }
      },
    );
    const europe = (this.#europe = repeat(
      async (signal) => {
        const result = await dashboardData(signal, (signal) =>
          getEurope({ query: { zone: this.seriesZone }, signal }),
        );
        if (result.mode !== 'private-live-europe') throw new Error('Unexpected mode.');
        this.now = Date.now();
        this.europe = result;
        this.europeError = '';
        return result.next_change_ms;
      },
      (failure) => {
        this.europeError = reasonOf(failure);
      },
      () => changes.up(),
    ));
    const sweden = repeat(
      async (signal) => {
        const result = await dashboardData(signal, (signal) => getSweden({ signal }));
        if (result.mode !== 'private-live') throw new Error('Unexpected mode.');
        this.now = Date.now();
        this.snapshot = result;
        this.error = '';
        return result.next_change_ms;
      },
      (failure) => {
        this.now = Date.now();
        this.error = reasonOf(failure);
      },
      () => changes.up(),
    );
    // A price that has ended must go even when the server does not answer.
    const quarter = setInterval(() => {
      if (Math.floor(Date.now() / QUARTER) !== Math.floor(this.now / QUARTER)) this.now = Date.now();
    }, 5000);
    return () => {
      active = false;
      request.abort();
      clearTimeout(zonesTimer);
      clearInterval(quarter);
      changes.stop();
      frequency.stop();
      sweden.stop();
      europe.stop();
      if (this.#europe === europe) this.#europe = undefined;
    };
  }

  #followProduction(zone: string) {
    const production = repeat(
      async (signal) => {
        const result = await dashboardData(signal, (signal) => getProduction({ query: { zone }, signal }));
        this.production = result;
        this.productionError = '';
        return result.next_change_ms;
      },
      (failure) => {
        this.productionError = `Production is unavailable. ${reasonOf(failure)}`;
        if (this.production) this.production = { ...this.production, generation_status: 'stale' };
      },
    );
    // Normal production is independent of the actual production. Keep an
    // available comparison through ordinary refreshes without flashing a
    // spinner; show waiting only for an initial read or a real background fill.
    let answered = false,
      filling = false;
    const usual = repeat(
      async (signal) => {
        if (!answered || filling) this.normalStatus = 'loading';
        const result = await dashboardData(signal, (signal) => getUsual({ query: { zone }, signal }));
        if (signal.aborted) return result.next_change_ms;
        if (result.zone !== zone) throw new Error('Normal production answer is for another zone.');
        answered = true;
        filling = result.reading;
        this.usual = result;
        this.normalStatus = filling ? 'loading' : 'ready';
        return result.next_change_ms;
      },
      () => {
        this.normalStatus = 'error';
      },
    );
    return () => {
      production.stop();
      usual.stop();
    };
  }
}
