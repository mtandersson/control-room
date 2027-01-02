import type { EuropeBorder, EuropeSnapshot, FlowSeries, LinkNormal } from '../api/generated/types.gen';
import { confidenceOf, typicalRange } from './normal-range.ts';
import type { NormalConfidence } from '../api/generated/types.gen';
import type { Reading } from './model';
import { iso } from './model.ts';
import { ENTSOE, flowValue, isTradeLimit, maximumAlongFlow, shareOfMaximum } from './europe-model.ts';

export const LINK_HISTORY_HOURS = 24;
export type LinkIdentity = Pick<EuropeBorder, 'a' | 'b'>;
export const linkId = ({ a, b }: LinkIdentity) => `${a}-${b}`;
export const findLink = (snapshot: EuropeSnapshot | null, id: string | null) =>
  id === null ? null : (snapshot?.borders.find((border) => linkId(border) === id) ?? null);

/** Never substitute an adjacent frame while the selected time is loading. */
export function linkFrame(
  live: EuropeSnapshot | null,
  past: EuropeSnapshot | null,
  when: number | null,
): EuropeSnapshot | null {
  return when === null ? live : past?.at && Date.parse(past.at) === when ? past : null;
}

/** The existing Europe endpoint serves history only for an endpoint of the
 * selected connection (30h normally, 60h for daily sources). Keep the selected
 * area independently, and reuse its series when it already owns this link. */
export const seriesZoneForLink = (link: LinkIdentity, selected: string) =>
  link.a === selected || link.b === selected ? selected : link.a;

function seriesFor(frame: EuropeSnapshot, link: LinkIdentity): FlowSeries | undefined {
  return frame.flow_series.find(
    (s) => (s.a === link.a && s.b === link.b) || (s.a === link.b && s.b === link.a),
  );
}

/** Source must name the one exact stored source, never the default operator
 * or a guessed publisher when the actual series mixes routes. */
export function flowHistorySource(frame: EuropeSnapshot | null, link: LinkIdentity): string | null {
  if (!frame || (frame.series_zone !== link.a && frame.series_zone !== link.b)) return null;
  return seriesFor(frame, link)?.source ?? null;
}

export type NormalBand = {
  start: string;
  end: string;
  low: number;
  q25?: number;
  normal: number;
  q75?: number;
  high: number;
  days: number;
  confidence: NormalConfidence;
};

/** A late response for a different border, source or hour must not be shown. */
export function linkNormalBands(
  answer: LinkNormal | null,
  link: LinkIdentity,
  source: string | null,
  at: number,
  partial = false,
): NormalBand[] {
  if (
    !answer ||
    answer.a !== link.a ||
    answer.b !== link.b ||
    answer.source_id !== source ||
    Date.parse(answer.at) !== at ||
    answer.partial !== partial
  )
    return [];
  return answer.hours.flatMap((hour) => {
    const range = hour.range,
      start = Date.parse(hour.start),
      end = Date.parse(hour.end);
    if (
      !range ||
      !confidenceOf(range, hour.days) ||
      !Number.isFinite(start) ||
      end - start !== 3_600_000 ||
      end > at + (partial ? 3_600_000 : 0) ||
      start < at - 24 * 3_600_000 ||
      ![range.low, range.normal, range.high].every(Number.isFinite) ||
      range.low > range.normal ||
      range.normal > range.high
    )
      return [];
    return [
      {
        start: hour.start,
        end: hour.end,
        low: range.low,
        normal: range.normal,
        high: range.high,
        ...typicalRange(range),
        days: hour.days,
        confidence: confidenceOf(range, hour.days)!,
      },
    ];
  });
}

/** Clip measured intervals to the displayed 24 hours, without interpolating
 * gaps or changing direction. The server chooses a single publisher's series. */
export function flowHistory(frame: EuropeSnapshot | null, link: LinkIdentity, end: number): Reading[] | null {
  if (!frame || (frame.series_zone !== link.a && frame.series_zone !== link.b)) return null;
  const series = seriesFor(frame, link);
  const from = end - LINK_HISTORY_HOURS * 3_600_000;
  const flow = findLink(frame, linkId(link))?.flow;
  const source = flow ? (flow.source ?? ENTSOE) : '';
  return (series?.points ?? [])
    .flatMap((p) => {
      const start = Math.max(from, Date.parse(p.start)),
        stop = Math.min(end, Date.parse(p.end));
      if (!(stop > start) || !Number.isFinite(p.value)) return [];
      return [
        {
          start: iso(start),
          end: iso(stop),
          value: series!.a === link.a ? p.value : -p.value,
          unit: 'MW',
          source,
          quality: 'reported',
        },
      ];
    })
    .sort((a, b) => Date.parse(a.start) - Date.parse(b.start));
}

/** The published capacity at the reading must actually match that time.
 * An observed zero has no direction, so a directional share is meaningless. */
export function linkMeasures(border: EuropeBorder | null, when: number | null = null) {
  const flow = border?.flow ?? null;
  const aligned =
    flow &&
    flow.mw !== 0 &&
    border?.capacity_kind &&
    border.capacity_at_flow &&
    Date.parse(flow.at) === Date.parse(border.capacity_at_flow.at);
  const maximum = aligned ? maximumAlongFlow(border!) : null;
  const share = aligned ? shareOfMaximum(border!) : null;
  const tradeLimit = aligned && isTradeLimit(border!);
  // This spread is computed at the exact flow timestamp by the API, in its
  // observed direction. Zero has no sending or receiving zone.
  const spread =
    flow && flow.mw !== 0 && border?.price_spread != null && Number.isFinite(border.price_spread)
      ? border.price_spread
      : null;
  const value = spread === null ? null : flowValue(border!);
  // A historical frame's directional capacity must apply to the selected
  // instant. For 'now', the API may provide the latest earlier reading and
  // its applicable time is displayed explicitly.
  const available = border?.capacity_now;
  const directional =
    border?.capacity_kind &&
    available &&
    Number.isFinite(Date.parse(available.at)) &&
    (when === null || Date.parse(available.at) === when)
      ? available
      : null;
  return { flow, maximum, share, tradeLimit: !!tradeLimit, spread, value, directional };
}
