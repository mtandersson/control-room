<script lang="ts" generics="T extends string|number|boolean">
  type Choice = {value:T;label:string;title?:string};
  let { label, choices, value, onchoose, variant='joined', prefix }: {
    label:string;choices:readonly Choice[];value:T;onchoose:(value:T)=>void;
    variant?:'joined'|'flow'|'days'|'scale'|'history';prefix?:string;
  }=$props();
  const classes={joined:'group',flow:'flow-choice',days:'days',scale:'scale-choice',history:'choices'};
</script>
<div class={classes[variant]} role="group" aria-label={label}>
  {#if prefix}<span>{prefix}</span>{/if}
  {#each choices as choice (choice.value)}<button type="button" title={choice.title} aria-pressed={choice.value===value} onclick={()=>onchoose(choice.value)}>{choice.label}</button>{/each}
</div>
<style>
  .group { display:flex; }
  .group button { border-radius:0; margin-left:-1px; position:relative; }
  .group button:first-child { border-radius:7px 0 0 7px; margin-left:0; }
  .group button:last-child { border-radius:0 7px 7px 0; }
  .group button[aria-pressed=true] { font-weight:650; z-index:1; }
  .flow-choice { display:flex; gap:3px; padding:3px; border-radius:10px; }
  .flow-choice button { border:0; background:transparent; font-size:13px; }
  .days { display:flex; gap:3px; }
  .days button { font-size:12px; min-height:32px; padding:3px 10px; }
  .flow-choice button[aria-pressed=true], .days button[aria-pressed=true] { background:#d8e8f5; color:#0b1521; }
  .scale-choice { display:flex; align-items:center; gap:4px; font-size:11px; }
  .scale-choice span { color:var(--muted); margin-right:2px; }
  .scale-choice button { font-size:11px; min-height:28px; padding:3px 9px; }
  .scale-choice button[aria-pressed=true] { border-color:currentColor; font-weight:700; }
  .choices { display:flex; flex-wrap:wrap; gap:4px; }
  .choices button { font-size:11px; padding:4px 7px; min-height:30px; }
  .choices button[aria-pressed=true] { border-color:var(--accent); }
</style>
