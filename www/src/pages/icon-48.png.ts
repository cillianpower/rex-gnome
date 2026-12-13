import type { APIRoute } from 'astro';
import { renderIcon } from '../og.mjs';

// For browsers that can't show an SVG icon.
export const GET: APIRoute = async () =>
  new Response(new Uint8Array(await renderIcon(48, false)), { headers: { 'Content-Type': 'image/png' } });
