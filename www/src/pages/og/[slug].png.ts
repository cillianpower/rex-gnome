import type { APIRoute } from 'astro';
import { pageMeta, type PageMeta } from '../../meta';
import { renderOg } from '../../og.mjs';

export async function getStaticPaths() {
  return (await pageMeta()).map((page) => ({ params: { slug: page.slug || 'index' }, props: { page } }));
}

export const GET: APIRoute<{ page: PageMeta }> = async ({ props }) => {
  // The picture of the first page names the app, not the page.
  const page = props.page.slug ? props.page : { ...props.page, title: 'rex-gnome', section: undefined };
  const png = await renderOg(page);
  return new Response(new Uint8Array(png), { headers: { 'Content-Type': 'image/png' } });
};
