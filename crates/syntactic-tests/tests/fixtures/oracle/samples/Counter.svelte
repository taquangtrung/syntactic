<script>
  import { onMount } from "svelte";
  export let start = 0;
  let count = start;
  $: doubled = count * 2;
  onMount(() => console.log("mounted"));
</script>

<button on:click={() => count += 1} class:big={count > 5}>
  Clicked {count} {count === 1 ? "time" : "times"}
</button>

{#if doubled > 10}
  <p>Big: {doubled}</p>
{:else}
  <p>Small</p>
{/if}

{#each [1, 2, 3] as n (n)}
  <span>{n}</span>
{/each}

<style>
  button { font-size: 2em; }
</style>
