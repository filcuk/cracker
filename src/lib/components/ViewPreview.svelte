<script lang="ts">
  // Outline of a window mode with two accounts, for the Settings view
  // picker's hover cards (Segmented; the loop runs while its option is
  // hovered or focused). The auto modes loop between their two states:
  // Auto-collapse between full and collapsed accounts, Auto-minimise
  // between full and mini.
  interface Props {
    mode: "full" | "mini" | "auto-collapse" | "auto-mini";
  }
  let { mode }: Props = $props();
</script>

<div class="preview {mode}" aria-hidden="true">
  <div class="edge"></div>
  <div class="fill"></div>
  <div class="acct a1"></div>
  <div class="acct a2"></div>
</div>

<style>
  /* 120 × 64 stage. Every shape is a full-stage layer cut out with
     `clip-path: inset(top right bottom left round radius)`: it morphs
     smoothly at sub-pixel precision (animating left/top/width/height
     snapped to whole pixels and looked choppy), and the corners stay round
     at any size. The window's outline is `edge` with `fill` 1.5px inside it.
     Accounts sit 7px inside the window's sides and bottom, 4px apart (3px
     collapsed); the full view leaves a 12px band at the top for the title
     bar. */
  .preview {
    position: relative;
    width: 120px;
    height: 64px;
    flex-shrink: 0;
  }
  .preview > * {
    position: absolute;
    inset: 0;
  }
  .edge {
    background: var(--muted);
  }
  .fill {
    background: color-mix(in srgb, var(--bg-opaque) 94%, white);
  }
  .acct {
    background: color-mix(in srgb, var(--ok) 55%, var(--bg-opaque));
  }

  /* Full: a window (title bar gap at the top) with two account cards. */
  .edge {
    clip-path: inset(4px 10px 4px 10px round 6px);
  }
  .fill {
    clip-path: inset(5.5px 11.5px 5.5px 11.5px round 4.5px);
  }
  .a1 {
    clip-path: inset(16px 17px 31.5px 17px round 3px);
  }
  .a2 {
    clip-path: inset(36.5px 17px 11px 17px round 3px);
  }

  /* Mini: a pill with two rings. */
  .mini .edge {
    clip-path: inset(21px 30px 21px 30px round 11px);
  }
  .mini .fill {
    clip-path: inset(22.5px 31.5px 22.5px 31.5px round 9.5px);
  }
  .mini .a1 {
    clip-path: inset(26px 68px 26px 40px round 6px);
  }
  .mini .a2 {
    clip-path: inset(26px 52px 26px 56px round 6px);
  }

  /* Auto modes: morph to the other state and back, holding each briefly.
     Only while the card is shown, so each hover starts from the beginning;
     the negative delay skips the first hold so the morph starts at once. */
  :global(label:is(:hover, :has(input:focus-visible))) .auto-mini .edge {
    animation: edge-mini 1.56s ease-in-out -0.31s infinite alternate;
  }
  :global(label:is(:hover, :has(input:focus-visible))) .auto-mini .fill {
    animation: fill-mini 1.56s ease-in-out -0.31s infinite alternate;
  }
  :global(label:is(:hover, :has(input:focus-visible))) .auto-mini .a1 {
    animation: a1-mini 1.56s ease-in-out -0.31s infinite alternate;
  }
  :global(label:is(:hover, :has(input:focus-visible))) .auto-mini .a2 {
    animation: a2-mini 1.56s ease-in-out -0.31s infinite alternate;
  }
  :global(label:is(:hover, :has(input:focus-visible))) .auto-collapse .edge {
    animation: edge-collapse 1.56s ease-in-out -0.31s infinite alternate;
  }
  :global(label:is(:hover, :has(input:focus-visible))) .auto-collapse .fill {
    animation: fill-collapse 1.56s ease-in-out -0.31s infinite alternate;
  }
  :global(label:is(:hover, :has(input:focus-visible))) .auto-collapse .a1 {
    animation: a1-collapse 1.56s ease-in-out -0.31s infinite alternate;
  }
  :global(label:is(:hover, :has(input:focus-visible))) .auto-collapse .a2 {
    animation: a2-collapse 1.56s ease-in-out -0.31s infinite alternate;
  }

  @keyframes edge-mini {
    0%,
    20% {
      clip-path: inset(4px 10px 4px 10px round 6px);
    }
    80%,
    100% {
      clip-path: inset(21px 30px 21px 30px round 11px);
    }
  }
  @keyframes fill-mini {
    0%,
    20% {
      clip-path: inset(5.5px 11.5px 5.5px 11.5px round 4.5px);
    }
    80%,
    100% {
      clip-path: inset(22.5px 31.5px 22.5px 31.5px round 9.5px);
    }
  }
  @keyframes a1-mini {
    0%,
    20% {
      clip-path: inset(16px 17px 31.5px 17px round 3px);
    }
    80%,
    100% {
      clip-path: inset(26px 68px 26px 40px round 6px);
    }
  }
  @keyframes a2-mini {
    0%,
    20% {
      clip-path: inset(36.5px 17px 11px 17px round 3px);
    }
    80%,
    100% {
      clip-path: inset(26px 52px 26px 56px round 6px);
    }
  }

  /* Collapsed: the same window (title bar gap kept), shorter, with one-line accounts. */
  @keyframes edge-collapse {
    0%,
    20% {
      clip-path: inset(4px 10px 4px 10px round 6px);
    }
    80%,
    100% {
      clip-path: inset(13px 10px 13px 10px round 6px);
    }
  }
  @keyframes fill-collapse {
    0%,
    20% {
      clip-path: inset(5.5px 11.5px 5.5px 11.5px round 4.5px);
    }
    80%,
    100% {
      clip-path: inset(14.5px 11.5px 14.5px 11.5px round 4.5px);
    }
  }
  @keyframes a1-collapse {
    0%,
    20% {
      clip-path: inset(16px 17px 31.5px 17px round 3px);
    }
    80%,
    100% {
      clip-path: inset(25px 17px 31px 17px round 2px);
    }
  }
  @keyframes a2-collapse {
    0%,
    20% {
      clip-path: inset(36.5px 17px 11px 17px round 3px);
    }
    80%,
    100% {
      clip-path: inset(36px 17px 20px 17px round 2px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .preview > * {
      animation: none !important;
    }
  }
</style>
