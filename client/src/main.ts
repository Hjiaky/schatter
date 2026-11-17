import { mount } from 'svelte';
import './theme/tokens.css';
import './theme/themes.css';
import './base.css';
import './controls.css';
import App from './App.svelte';

const target = document.getElementById('app');
if (!target) throw new Error('missing #app');

export default mount(App, { target });
