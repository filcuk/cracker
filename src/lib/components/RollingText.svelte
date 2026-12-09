<script lang="ts">
  // Text whose changed characters roll like an odometer: the old one slides
  // out and the new one slides in, upwards when the number rises, downwards
  // when it falls. Unchanged characters stay put. Nothing animates on first
  // render or with reduced motion.
  import { cubicOut } from "svelte/easing";

  let { text }: { text: string } = $props();

  const DURATION = 300;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;

  /** 1: rolling up (value rose), -1: down. Non-numbers roll up. */
  // Read only by `roll`, outside any reactive context: a plain variable.
  let dir = 1;
  let prev: string | undefined;
  $effect.pre(() => {
    const [a, b] = [parseFloat(prev ?? ""), parseFloat(text)];
    dir = Number.isFinite(a) && Number.isFinite(b) && b < a ? -1 : 1;
    prev = text;
  });

  // Keyed by position from the right, so the units stay the units when the
  // length changes (9% → 10%).
  const cells = $derived([...text].map((ch, i, all) => ({ ch, pos: all.length - i })));

  function roll(_node: Element, { enter }: { enter: boolean }) {
    const d = dir; // fixed for this transition
    return {
      duration: reduced ? 0 : DURATION,
      easing: cubicOut,
      // In: from one line below (rising) to place. Out: from place to one line above.
      css: (t: number) => `transform: translateY(${(enter ? 1 - t : t - 1) * d * 100}%)`,
    };
  }
</script>

<span class="rolling"
  ><span class="sr">{text}</span
  ><span aria-hidden="true"
    >{#each cells as cell (cell.pos)}<span class="cell"
        >{#key cell.ch}<span class="ch" in:roll={{ enter: true }} out:roll={{ enter: false }}
            >{cell.ch}</span
          >{/key}</span
      >{/each}</span
  ></span
>

<style>
  .rolling {
    display: inline-flex;
    white-space: pre;
  }
  .cell {
    /* Old and new characters overlap in one grid cell while they roll.
       clip-path, not overflow, so the baseline still lines up with siblings. */
    display: inline-grid;
    clip-path: inset(0);
  }
  .ch {
    grid-area: 1 / 1;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
