// Lets node load the client's TypeScript, whose imports leave out `.ts`
// (Vite resolves them): `node --import ./loader.mjs ...`.
import { register } from 'node:module';
register('data:text/javascript,' + encodeURIComponent(`
export async function resolve(spec, ctx, next) {
  try { return await next(spec, ctx); }
  catch (e) {
    if ((spec.startsWith('.') || spec.startsWith('/')) && !/\\.[a-z]+$/.test(spec)) return next(spec + '.ts', ctx);
    throw e;
  }
}`));
