// The UI's production dependencies carry allowed licences only (M18 18.1).
import { ALLOWED, licenceAllowed, rejected } from "../../scripts/licenses.mjs";

test("allowlist_covers_permissive_and_font_licences", () => {
  for (const id of ["MIT", "ISC", "Apache-2.0", "BSD-3-Clause", "OFL-1.1"]) expect(ALLOWED.has(id)).toBe(true);
});

test("an_or_expression_needs_one_allowed_choice", () => {
  expect(licenceAllowed("Apache-2.0 OR MIT")).toBe(true);
  expect(licenceAllowed("(GPL-3.0 OR MIT)")).toBe(true);
  expect(licenceAllowed("GPL-3.0 OR AGPL-3.0")).toBe(false);
});

test("an_and_expression_needs_every_part_allowed", () => {
  expect(licenceAllowed("MIT AND ISC")).toBe(true);
  expect(licenceAllowed("MIT AND GPL-2.0")).toBe(false);
});

test("the_allowlist_rejects_a_gpl_package", () => {
  const report = {
    MIT: [{ name: "a", versions: ["1.0.0"] }],
    "GPL-3.0": [{ name: "b", versions: ["2.0.0"] }],
    Unknown: [{ name: "c", versions: ["0.1.0"] }],
  };
  expect(rejected(report)).toEqual(["b@2.0.0 (GPL-3.0)", "c@0.1.0 (Unknown)"]);
});

test("a_malformed_report_is_refused", () => {
  expect(() => rejected(null)).toThrow(/report/);
  expect(() => rejected({ MIT: "x" })).toThrow(/MIT/);
});
