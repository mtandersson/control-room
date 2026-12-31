<script lang="ts">
  import type { Snippet } from 'svelte';
  let { className='table-scroll', label, labelledby, maxHeight, marginTop, marginBottom, element=$bindable(), onscroll, children }: {
    className?: string; label?: string; labelledby?: string; maxHeight?: string; marginTop?: string; marginBottom?: string;
    element?: HTMLDivElement; onscroll?: (event: Event) => void; children: Snippet;
  } = $props();
  let named = $derived(!!(label || labelledby));
</script>
<!-- svelte-ignore a11y_no_noninteractive_tabindex (named scroll areas must be keyboard-reachable) -->
<div class={className} bind:this={element} role={named?'region':undefined} aria-label={label} aria-labelledby={labelledby}
  tabindex={named?0:undefined} style:overflow={maxHeight?'auto':undefined} style:max-height={maxHeight}
  style:margin-top={marginTop} style:margin-bottom={marginBottom} {onscroll}>{@render children()}</div>
