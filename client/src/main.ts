import { mount } from 'svelte';
import './theme/tokens.css';
import './theme/themes.css';
import './base.css';
import './controls.css';
import App from './App.svelte';

const target = document.getElementById('app');
if (!target) throw new Error('missing #app');

// The specimen page shows every shared part in every theme. It exists in a
// development build only (`pnpm dev`, then /#specimen, or /#specimen=plum for one theme); the release build
// drops the branch and the page with it. docs/design/identity.md, section 10.3.
if (import.meta.env.DEV && /^#specimen\b/.test(location.hash)) {
  const { default: Specimen } = await import('./specimen/Specimen.svelte');
  mount(Specimen, { target });
} else {
  mount(App, { target });
}
