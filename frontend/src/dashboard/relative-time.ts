/** Whole hours behind the current map hour. Use compact visual text and a
 * spoken value for the native range control. */
export function relativeTime(hoursBack: number) {
  const hours = Math.max(0, Math.round(hoursBack));
  if (!hours) return { compact: 'Now', spoken: 'Now' };
  const days = Math.floor(hours / 24), remainder = hours % 24;
  const units = [days && `${days} day${days === 1 ? '' : 's'}`, remainder && `${remainder} hour${remainder === 1 ? '' : 's'}`].filter(Boolean);
  return {
    compact: `−${days ? `${days}d` : ''}${remainder ? `${remainder}h` : ''}`,
    spoken: `${units.join(' ')} ago`,
  };
}
