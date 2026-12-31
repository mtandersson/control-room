<script lang="ts">
  import type { ZoneAnchor } from '../api/generated/types.gen';
  import { zoneChoices } from './model';
  let { anchors, value, label, onSelect, maxWidth='100%', minWidth }: {
    anchors:ZoneAnchor[];value:string;label:string;onSelect:(zone:string)=>void;maxWidth?:string;minWidth?:string;
  }=$props();
</script>
<select aria-label={label} {value} onchange={e=>onSelect(e.currentTarget.value)} style:max-width={maxWidth} style:min-width={minWidth}>
  {#each zoneChoices(anchors) as anchor (anchor.id)}<option value={anchor.id}>{anchor.label}</option>{/each}
</select>
