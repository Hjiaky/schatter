import { mount, unmount } from 'svelte';
import './theme/tokens.css';
import './theme/themes.css';
import './base.css';
import './controls.css';
import { i18n } from './lib/i18n.svelte';
import { keyring } from './lib/keyring.svelte';
import { loadJson } from './lib/util';

const target = document.getElementById('app');
if (!target) throw new Error('missing #app');

// The specimen page shows every shared part in every theme. It exists in a
// development build only (`pnpm dev`, then /#specimen, or /#specimen=plum for one theme); the release build
// drops the branch and the page with it. docs/design/identity.md, section 10.3.
if (import.meta.env.DEV && /^#specimen\b/.test(location.hash)) {
  const { default: Specimen } = await import('./specimen/Specimen.svelte');
  mount(Specimen, { target });
} else {
  // The app is somebody from its first line on (lib/app.svelte.ts), so it is loaded once there is
  // an identity: in the desktop app that may first have to be opened with the system's keyring.
  const start = async () => {
    const { default: App } = await import('./App.svelte');
    mount(App, { target });
  };
  const why = await keyring.begin();
  if (!why) await start();
  else {
    i18n.use(loadJson<{ language?: unknown }>('schatter.settings', {})?.language);
    const { default: Locked } = await import('./components/Locked.svelte');
    const shown = mount(Locked, {
      target,
      props: {
        first: why,
        onopen: () => {
          void unmount(shown);
          void start();
        },
      },
    });
  }
}
