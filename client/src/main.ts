import { mount, unmount } from 'svelte';
import './theme/tokens.css';
import './theme/themes.css';
import './base.css';
import './controls.css';
import { i18n, t } from './lib/i18n.svelte';
import { keyring } from './lib/keyring.svelte';
import type { KeyringWhy } from './lib/protocol';
import { loadJson } from './lib/util';

/** The language chosen, before the app's settings are there to say it. */
const speak = () => i18n.use(loadJson<{ language?: unknown }>('schatter.settings', {})?.language);

/** Whatever goes wrong before the app stands is said: an empty window helps nobody. */
function failed(e: unknown): undefined {
  console.error('[schatter] not started', e);
  speak();
  const say = Object.assign(document.createElement('p'), { textContent: t('core.start.failed') });
  const what = Object.assign(document.createElement('p'), { textContent: e instanceof Error ? e.message : String(e) });
  const again = Object.assign(document.createElement('button'), { className: 'btn primary', textContent: t('core.view.again'), onclick: () => location.reload() });
  const box = Object.assign(document.createElement('div'), { className: 'not-started', role: 'alert' });
  box.dataset.testid = 'not-started';
  box.append(say, what, again);
  target.replaceChildren(box);
}

const target = document.getElementById('app')!;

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
    try {
      const { default: App } = await import('./App.svelte');
      mount(App, { target });
    } catch (e) {
      failed(e);
    }
  };
  // Whatever goes wrong there, a sealed identity is not somebody new: the window says so and tries again.
  const why = await keyring.begin().catch((e) => {
    console.error('[schatter] the keyring', e);
    return keyring.shut ? ('late' as const) : keyring.there ? null : failed(e);
  });
  if (why === null) await start();
  else if (why) await locked(why).catch(failed);

  async function locked(why: KeyringWhy) {
    speak();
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
