<script lang="ts">
  // Temporary debug view of the usage snapshot; replaced by the widget in step 3.
  import { onMount } from "svelte";
  import { getSnapshot, onUsageUpdated, refreshNow, type Snapshot } from "$lib/api";

  let snapshot = $state<Snapshot | null>(null);

  onMount(() => {
    getSnapshot().then((s) => (snapshot = s));
    const unlisten = onUsageUpdated((s) => (snapshot = s));
    return () => void unlisten.then((f) => f());
  });
</script>

<main>
  <button onclick={refreshNow}>Refresh</button>
  <pre>{JSON.stringify(snapshot, null, 2)}</pre>
</main>

<style>
  main { font-family: system-ui, sans-serif; padding: 1rem; }
  pre { font-size: 12px; }
</style>
