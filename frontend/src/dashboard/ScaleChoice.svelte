<script lang="ts">
  import ChoiceGroup from './ChoiceGroup.svelte';
  import type { ScaleMode } from './price-scale';
  let { mode, onchoose, prefix }: { mode: ScaleMode; onchoose: (mode: ScaleMode) => void; prefix?: string } =
    $props();
</script>

<ChoiceGroup
  variant="scale"
  label="Price colour scale"
  {prefix}
  value={mode}
  {onchoose}
  choices={[
    { value: 'relative', label: 'Relative', title: 'Compared with the other prices shown' },
    { value: 'fixed', label: 'Fixed', title: 'The same price always has the same colour' },
  ]}
/>
