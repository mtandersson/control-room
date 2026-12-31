<script lang="ts">
  import ChoiceGroup from './ChoiceGroup.svelte';
  import type { ScaleMode } from './price-scale';
  let { mode, onchoose }: { mode: ScaleMode; onchoose: (mode: ScaleMode) => void } = $props();
</script>
<ChoiceGroup variant="scale" label="Price colour scale" prefix="Colours" value={mode} {onchoose} choices={[
  {value:'relative',label:'Relative',title:'Compared with the other prices shown'},
  {value:'fixed',label:'Fixed',title:'The same price always has the same colour'},
]}/>
