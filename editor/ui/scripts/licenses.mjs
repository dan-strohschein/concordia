// Licence rules for the UI's production dependencies (M18 18.1); `check-licenses.mjs` applies them.

/** SPDX ids a production dependency may carry. */
export const ALLOWED = new Set(["MIT", "ISC", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "OFL-1.1"]);

/**
 * Whether an SPDX expression is allowed: every part of an AND, or one choice of an OR.
 * @param {unknown} expression
 * @returns {boolean}
 */
export function licenceAllowed(expression) {
  if (typeof expression !== "string" || expression.trim() === "") return false;
  const flat = expression.replace(/[()]/g, " ").trim();
  if (/\sAND\s/.test(flat)) return flat.split(/\s+AND\s+/).every(licenceAllowed);
  return flat.split(/\s+OR\s+/).some((id) => ALLOWED.has(id.trim()));
}

/**
 * The packages in a `pnpm licenses list --json` report whose licence is not allowed, as `name@versions (licence)`.
 * @param {unknown} report
 * @returns {string[]}
 */
export function rejected(report) {
  if (report === null || typeof report !== "object" || Array.isArray(report)) {
    throw new TypeError("the licence report must be an object of licence → packages");
  }
  return Object.entries(report)
    .flatMap(([licence, packages]) => {
      if (!Array.isArray(packages)) throw new TypeError(`the licence report's ${licence} entry must be a list`);
      if (licenceAllowed(licence)) return [];
      return packages.map((p) => `${p.name}@${(p.versions ?? []).join(",")} (${licence})`);
    })
    .sort();
}
