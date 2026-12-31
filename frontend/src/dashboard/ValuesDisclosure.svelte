<script lang="ts">
  import type { Snippet } from 'svelte';
  import ScrollRegion from './ScrollRegion.svelte';
  let { title, className='', scrollClass='table-scroll', label, maxHeight, marginTop, fontSize, children }: {
    title:string; className?:string; scrollClass?:string; label?:string; maxHeight?:string; marginTop?:string; fontSize?:string; children:Snippet;
  } = $props();
</script>
<details class={className}><summary style:font-size={fontSize} style:min-height={fontSize?'28px':undefined} style:cursor={fontSize?'pointer':undefined}>{title}</summary>
  <ScrollRegion className={scrollClass} {label} {maxHeight} {marginTop}>{@render children()}</ScrollRegion>
</details>
