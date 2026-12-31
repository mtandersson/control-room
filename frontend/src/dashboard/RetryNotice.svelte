<script lang="ts">
  let { message, retry, label='Try again', className='error' }: {message:string;retry:()=>void;label?:string;className?:string}=$props();
</script>
<p class={className} role="alert">{message} <button type="button" onclick={retry}>{label}</button></p>
