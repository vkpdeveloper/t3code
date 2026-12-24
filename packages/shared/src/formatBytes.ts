const decimalFormatters = new Map<string, Intl.NumberFormat>();

/** Clients pass their UI locale; English (and the server, which passes none) keeps a point. */
export function formatDecimal(value: number, digits: number, locale = "en-US"): string {
  const key = `${locale}:${digits}`;
  let formatter = decimalFormatters.get(key);
  if (formatter === undefined) {
    formatter = new Intl.NumberFormat(locale, {
      minimumFractionDigits: digits,
      maximumFractionDigits: digits,
      useGrouping: false,
    });
    decimalFormatters.set(key, formatter);
  }
  // Rounded here, because Hermes on iOS rounds Intl.NumberFormat half-even.
  return formatter.format(Number(value.toFixed(digits)));
}

export function formatBytes(bytes: number, locale?: string): string {
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  const kbDigits = kb < 10 ? 1 : 0;
  if (Number(kb.toFixed(kbDigits)) < 1024) return `${formatDecimal(kb, kbDigits, locale)} KB`;
  const mb = bytes / (1024 * 1024);
  const mbDigits = mb < 10 ? 1 : 0;
  if (Number(mb.toFixed(mbDigits)) < 1024) return `${formatDecimal(mb, mbDigits, locale)} MB`;
  return `${formatDecimal(bytes / 1024 ** 3, 1, locale)} GB`;
}
