// Months are "YYYY-MM", so they compare as strings.

/** The month `count` months after `month`, or before it when negative. */
export function shiftMonth(month: string, count: number) {
  const [year, number] = month.split("-").map(Number);
  const months = year * 12 + number - 1 + count;
  return `${Math.floor(months / 12)}-${String((months % 12) + 1).padStart(2, "0")}`;
}

/** In local time. */
export const currentMonth = () =>
  new Date().toLocaleDateString("sv").slice(0, 7);

/** Such as "December 2026". */
export function monthName(month: string) {
  const [year, number] = month.split("-").map(Number);
  return new Date(year, number - 1).toLocaleDateString("en", {
    month: "long",
    year: "numeric",
  });
}

/** Such as "December 1, 2026". */
export function dayName(date: string) {
  const [year, month, day] = date.split("-").map(Number);
  return new Date(year, month - 1, day).toLocaleDateString("en", {
    dateStyle: "long",
  });
}

/** Such as "January to March 2026", for months in order. */
export function monthRange(months: string[]) {
  const [first, last] = [months[0], months[months.length - 1]].map(monthName);
  if (first === last) return first;
  const isSameYear =
    months[0].slice(0, 4) === months[months.length - 1].slice(0, 4);
  return `${isSameYear ? first.split(" ")[0] : first} to ${last}`;
}
