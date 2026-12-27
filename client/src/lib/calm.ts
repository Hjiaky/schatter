// Whether less motion is asked for: by the system, or by "Show less motion" in the settings.
import { app } from './app.svelte';

export const calm = (): boolean => !!app.settings.data.lessMotion || window.matchMedia('(prefers-reduced-motion: reduce)').matches;
