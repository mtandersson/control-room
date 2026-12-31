<script lang="ts">
  import type { ThemeMode } from './theme';
  /** A sun in the light look and a moon in the dark one. */
  let { dark, onchoose }: { dark: boolean; onchoose: (mode: ThemeMode) => void } = $props();
  let name = $derived(dark ? 'Dark theme. Switch to light' : 'Light theme. Switch to dark');
</script>
<button type="button" class="theme-choice" aria-label={name} title={name} onclick={() => onchoose(dark ? 'light' : 'dark')}>
  <svg viewBox="0 0 24 24" aria-hidden="true">{#if dark}<path d="M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5Z"/>{:else}<circle cx="12" cy="12" r="4"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.1 2.1M19.1 4.9 17 7M7 17l-2.1 2.1"/>{/if}</svg>
</button>
<style>
  .theme-choice { display: grid; place-items: center; width: 40px; height: 40px; padding: 0; flex: none; }
  svg { width: 20px; height: 20px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
</style>
