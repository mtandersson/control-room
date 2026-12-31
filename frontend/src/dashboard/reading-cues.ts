import type { Status } from '../api/generated/types.gen';

/** The current price's series status describes the read, not an expired
 * delivery interval's validity. Don't call a retained but valid price stale
 * by age, and don't confuse a reported zero with no price. */
export function priceCue(status: Status | undefined, value: number | null): string {
  if (!status || (value !== null && status !== 'stale')) return '';
  if (value !== null) return 'Refresh failed';
  if (status === 'pending') return 'Not read yet';
  return 'No current price';
}

/** The physical-flow credit for Energinet's ElectricityProdex5MinRealtime in
 * the rights registry explicitly identifies preliminary measurements. No
 * other source or measure is classified from the provider name alone. */
export function preliminaryFlow(source: string | null | undefined): boolean {
  return source === 'energinet';
}

/** Only an explicit failure of the latest read is reported; historical
 * selections must not be marked stale simply for being from another time. */
export function flowCues(source: string | null | undefined, status: Status | undefined, historical: boolean): string[] {
  return [
    ...(preliminaryFlow(source) ? ['Preliminary'] : []),
    ...(!historical && status === 'stale' ? ['Refresh failed'] : []),
  ];
}
