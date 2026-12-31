<script lang="ts">
  import type { Snippet } from 'svelte';
  /** The shared map drawer, irrespective of the selected object. */
  let { variant, label, title, onClose, children }: {
    variant: 'zone-panel'|'link-panel'; label: string; title: string; onClose: () => void; children: Snippet;
  } = $props();
</script>
<aside class={['map-detail-panel', variant]} aria-label={label}>
  <div class="panel-head"><h2 tabindex="-1">{title}</h2><button type="button" aria-label="Close panel" onclick={onClose}>×</button></div>
  {@render children()}
</aside>
<style>
  /* Both details drawers use the same geometry, including large map scaling. */
  .map-detail-panel { position:absolute; z-index:6; right:10px; top:10px; bottom:10px; width:400px; max-width:calc(100% - 20px); overflow:auto; padding:14px 18px; border-radius:12px; background:var(--card); border:1px solid var(--line); box-shadow:0 6px 24px #0003; zoom:var(--s, 1); }
  /* Loading or missing historical content can remove the scrollbar. Keep
     the zone chart width fixed instead of resizing and redrawing it. */
  .map-detail-panel.zone-panel { scrollbar-gutter:stable; }
  .panel-head { display:flex; justify-content:space-between; align-items:center; gap:8px; }
  .panel-head h2 { font-size:22px; margin:0; outline:0; }
  .panel-head button { font-size:20px; min-width:40px; min-height:40px; }
  @media (max-width:680px) { .map-detail-panel { left:0; right:0; bottom:0; top:40%; width:auto; max-width:none; border-radius:18px 18px 0 0; } .panel-head button { min-width:44px; min-height:44px; flex:none; } }
</style>
