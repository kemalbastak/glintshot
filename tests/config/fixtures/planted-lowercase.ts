export function fold(value: string): string[] {
  const lower = value.toLowerCase();
  const upper = value.toUpperCase();
  return [lower, upper, 'ABC'.toLowerCase(), `abc`.toUpperCase()];
}
