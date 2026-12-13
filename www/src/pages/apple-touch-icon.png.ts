import type { APIRoute } from 'astro';
import { renderIcon } from '../og.mjs';

// Phones show this picture without transparency, so it has a background.
export const GET: APIRoute = async () =>
  new Response(new Uint8Array(await renderIcon(180, true)), { headers: { 'Content-Type': 'image/png' } });
