// The page's first paint is the loading screen (ADR-0382): plain HTML in #root, before any script
// runs, so a new window never shows only its title bar. React replaces it when the editor mounts.
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { colourLiterals } from "../../src/theme/literals";
import { staticLoadingHtml, withStaticLoading } from "../../src/theme/staticLoading";
import { colour } from "../../src/theme/tokens";

test("the_static_loading_screen_is_a_status_in_the_themes_colours", () => {
  const html = staticLoadingHtml();
  document.body.innerHTML = html;
  expect(document.querySelector('[role="status"]')?.textContent).toMatch(/Opening/);
  const themed = new Set<string>(Object.values(colour).map((c) => c.toLowerCase()));
  const used = colourLiterals(html).map((c) => c.text.toLowerCase());
  expect(used).toContain(colour.void.toLowerCase());
  expect(used.filter((c) => !themed.has(c))).toEqual([]);
});

test("the_static_loading_screen_leaves_the_page_background_alone", () => {
  // The native viewport shows through the page: only the loader is opaque, never body or html.
  expect(staticLoadingHtml()).not.toMatch(/(^|[\s}])(html|body)\s*[{,]/);
});

test("the_build_puts_it_inside_the_root", () => {
  const index = readFileSync(join(__dirname, "../../index.html"), "utf8");
  const built = withStaticLoading(index);
  document.documentElement.innerHTML = built.replace(/^<!doctype html>/i, "");
  expect(document.querySelector('#root [role="status"]')).not.toBeNull();
  expect(() => withStaticLoading("<body></body>")).toThrow(/#root/);
});
