// apps/desktop/scripts/remove-spa-404.mjs
// The desktop shell loads index.html for every route. A 404 file would hide that fallback.
import { rm } from 'node:fs/promises';

await rm(new URL('../build/404.html', import.meta.url), { force: true });
