// The page's first paint (ADR-0382): a plain-HTML loading screen in #root, in the theme's colours,
// shown before any script runs. React replaces it when the editor mounts. The build adds it
// (`vite.config.ts`); only the loader is opaque, as the native viewport shows through the page.
import { colour, font } from "./tokens.ts";

/** The loading screen's markup and its scoped style. */
export function staticLoadingHtml(): string {
  const style = [
    `.cn-first-paint{position:fixed;inset:0;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;background:${colour.void};color:${colour.haze};font:14px ${font.ui}}`,
    `.cn-first-paint b{font:700 16px ${font.display};letter-spacing:.04em;color:${colour.ion}}`,
    `.cn-first-paint i{width:14px;height:14px;border:2px solid ${colour.rim};border-top-color:${colour.ion};border-radius:50%;animation:cn-first-spin .9s linear infinite}`,
    `.cn-first-paint span{display:flex;align-items:center;gap:8px}`,
    `@keyframes cn-first-spin{to{transform:rotate(360deg)}}`,
    `@media (prefers-reduced-motion:reduce){.cn-first-paint i{animation:none}}`,
  ].join("");
  return (
    `<style>${style}</style>` +
    `<div class="cn-first-paint"><b>CONCORDIA</b>` +
    `<span role="status" aria-live="polite"><i aria-hidden="true"></i>Opening…</span></div>`
  );
}

/** `index.html` with the loading screen inside its empty `#root`. */
export function withStaticLoading(html: string): string {
  const root = '<div id="root"></div>';
  if (!html.includes(root)) throw new Error("index.html has no empty #root for the loading screen");
  return html.replace(root, `<div id="root">${staticLoadingHtml()}</div>`);
}
