<script lang="ts">
  import { getContext } from 'svelte';
  import { sourcesNavigation } from './source-display';
  const navigate = getContext<(() => void)|undefined>(sourcesNavigation);
  function follow(event: MouseEvent) {
    if (!navigate || event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    event.preventDefault(); navigate();
  }
</script>
<a href="?view=sources" onclick={follow}>All data sources</a>
