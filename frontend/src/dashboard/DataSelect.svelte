<script lang="ts">
  let {
    label,
    items,
    selected = $bindable(),
  }: {
    label: string;
    items: string[];
    selected: string[] | null;
  } = $props();
  let menu: HTMLDetailsElement;
  let search = $state('');
  let chosen = $derived(selected ?? items);
  function toggle(item: string, checked: boolean) {
    const next = checked ? [...chosen, item] : chosen.filter((v) => v !== item);
    selected = next.length === items.length ? null : next;
  }
  let shown = $derived(items.filter((item) => item.toLowerCase().includes(search.toLowerCase())));
  function close() {
    menu.open = false;
    search = '';
  }
</script>

<svelte:window
  onclick={(e) => {
    if (!menu.contains(e.target as Node)) close();
  }}
  onkeydown={(e) => {
    if (e.key === 'Escape' && menu.open) {
      close();
      menu.querySelector('summary')?.focus();
    }
  }}
/>
<details bind:this={menu}>
  <summary>
    {label}<span>
      {chosen.length === items.length && items.length
        ? 'All'
        : chosen.length === 1
          ? chosen[0] || 'Unspecified'
          : chosen.length + ' selected'}
    </span>
  </summary>
  <div>
    {#if items.length > 8}<input
        type="search"
        aria-label={'Search ' + label}
        placeholder="Search"
        bind:value={search}
      />{/if}
    <label>
      <input
        type="checkbox"
        checked={items.length > 0 && chosen.length === items.length}
        indeterminate={chosen.length > 0 && chosen.length < items.length}
        onchange={(e) => (selected = e.currentTarget.checked ? null : [])}
      />All
    </label>
    {#each shown as item (item)}
      <label>
        <input
          type="checkbox"
          checked={chosen.includes(item)}
          onchange={(e) => toggle(item, e.currentTarget.checked)}
        />{item || 'Unspecified'}
      </label>
    {/each}
  </div>
</details>

<style>
  details {
    position: relative;
    min-width: 0;
  }
  summary {
    display: block;
    color: var(--muted);
    cursor: pointer;
  }
  span,
  div {
    display: block;
    background: var(--card);
    border: 1px solid var(--line);
    border-radius: 7px;
    padding: 10px;
    margin-top: 5px;
    color: var(--normal);
  }
  span {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  span::after {
    content: '⌄';
    float: right;
  }
  div {
    position: absolute;
    z-index: 5;
    min-width: 100%;
    width: min(230px, 100%);
    max-height: 320px;
    overflow: auto;
    box-shadow: 0 12px 30px #0004;
  }
  label {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 7px 0;
    cursor: pointer;
    overflow-wrap: anywhere;
  }
  label:hover {
    background: var(--track);
  }
  input[type='search'] {
    width: 100%;
    padding: 6px;
  }
</style>
