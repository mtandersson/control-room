import { mount } from 'svelte';
import LiveDashboard from './dashboard/LiveDashboard.svelte';

mount(LiveDashboard, { target: document.getElementById('app')! });
