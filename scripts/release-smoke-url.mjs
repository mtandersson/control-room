// The native browser fixture proxy must never relay a request off its locally
// started offline server. URL accepts absolute and authority-form strings
// (including backslashes), so validate raw HTTP origin-form before resolving.
export function releaseRelayTarget(path, upstream) {
  if (typeof path!=='string' || !path.startsWith('/') || path.startsWith('//')
    || /[\\\u0000-\u0020\u007f#]/.test(path)) return null;
  try {
    const base=new URL(upstream), target=new URL(path,base);
    if(base.protocol!=='http:' || base.hostname!=='127.0.0.1' || base.username || base.password
      || target.origin!==base.origin || target.username || target.password) return null;
    return target;
  } catch { return null; }
}
