<!--
  Behind the glass: an aurora. Three soft fields of colour, in the accent's hue and
  two companions it's tuned with (ACCENTS in appearance-tokens.ts), drift over
  a minute or so, kept to the edges so the middle stays calm behind text. Film
  grain on top takes the banding out of the blur. It steps back while a
  conversation is on screen (scene.svelte.ts), holds still for reduced motion, and
  holds still while the window is in the background, so it costs nothing there.
  Plain CSS, so it paints with the first frame.
-->
<script lang="ts">
  import { onMount } from 'svelte'
  import { GLIDE_FALL_MS, GLIDE_RISE_MS, scene } from './scene.svelte'

  // Another app in front, or the window hidden: the drift is too slow to miss while paused,
  // and picks up where it stopped.
  let resting = $state(false)

  onMount(() => {
    const check = () =>
      (resting = document.visibilityState === 'hidden' || !document.hasFocus())
    check()
    window.addEventListener('focus', check)
    window.addEventListener('blur', check)
    document.addEventListener('visibilitychange', check)
    return () => {
      window.removeEventListener('focus', check)
      window.removeEventListener('blur', check)
      document.removeEventListener('visibilitychange', check)
    }
  })
</script>

<div class="cormux-backdrop" aria-hidden="true" data-od-id="backdrop">
  <div
    class="aurora"
    class:away={scene.away}
    class:gliding={scene.gliding}
    class:resting
    style:--glide-rise="{GLIDE_RISE_MS}ms"
    style:--glide-fall="{GLIDE_FALL_MS}ms"
    data-od-id="aurora"
  >
    <div class="field f1"></div>
    <div class="field f2"></div>
    <div class="field f3"></div>
  </div>
  <div class="grain"></div>
</div>

<style>
  .cormux-backdrop {
    position: fixed;
    inset: 0;
    z-index: 0;
    pointer-events: none;
    overflow: hidden;
    background: var(--backdrop);
    /* Lightness and strength of the fields; dark by default, light below. */
    --field-l: 0.45;
    --field-o: 0.75;
    --field-c: calc(0.15 * var(--aurora-vivid, 1));
  }

  :global(:root:not(.dark)) .cormux-backdrop {
    --field-l: 0.82;
    --field-o: 0.95;
    --field-c: calc(0.16 * var(--aurora-vivid, 1));
  }

  .aurora {
    position: absolute;
    inset: 0;
  }

  /* A conversation's going: the aurora steps back rather than compete with it, and
     holds still, so the glass over a streaming reply isn't redrawn for it too. */
  .aurora.away {
    opacity: 0.35;
  }
  .aurora.away .field,
  .aurora.resting .field {
    animation-play-state: paused;
  }

  /* Only starting a conversation or clearing one animates; moving between pages
     just shows or hides it. Coming forward is slow, stepping back is quick,
     with the greeting (thread-hero-out in app.css). */
  .aurora.gliding {
    transition: opacity var(--glide-rise) ease-out;
  }
  .aurora.gliding.away {
    transition: opacity var(--glide-fall) ease-in;
  }

  /* Each field is a radial gradient that fades out on its own rather than a blurred
     disc: it looks the same, and a CSS blur this size is costly to draw under glass
     that redraws while a reply streams. */
  .field {
    position: absolute;
    opacity: var(--field-o);
    background: radial-gradient(
      closest-side,
      var(--field),
      oklch(from var(--field) l c h / 45%) 45%,
      transparent
    );
  }

  /* Top right, the accent itself. */
  .f1 {
    width: 84vw;
    height: 84vw;
    right: -29vw;
    top: -41vw;
    --field: oklch(var(--field-l) var(--field-c) var(--aurora-h1, 257));
    animation: drift-1 48s ease-in-out infinite alternate;
  }

  /* Bottom left of the content area, the first companion. */
  .f2 {
    width: 68vw;
    height: 68vw;
    left: calc(var(--sidebar-w) - 23vw);
    bottom: -41vw;
    --field: oklch(
      var(--field-l) calc(var(--field-c) * 1.1) var(--aurora-h2, 305)
    );
    animation: drift-2 62s ease-in-out infinite alternate;
  }

  /* Bottom right, the second, a little fainter. */
  .f3 {
    width: 56vw;
    height: 56vw;
    right: -5vw;
    bottom: -23vw;
    --field: oklch(
      var(--field-l) calc(var(--field-c) * 0.9) var(--aurora-h3, 205)
    );
    opacity: calc(var(--field-o) * 0.75);
    animation: drift-3 37s ease-in-out infinite alternate;
  }

  @keyframes drift-1 {
    to {
      transform: translate(-22vw, 18vh) scale(1.15);
    }
  }
  @keyframes drift-2 {
    to {
      transform: translate(30vw, -22vh) scale(0.85);
    }
  }
  @keyframes drift-3 {
    to {
      transform: translate(-28vw, -30vh) scale(1.25);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .field {
      animation: none;
    }
  }

  .grain {
    position: absolute;
    inset: 0;
    background-image: url("data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='220' height='220'><filter id='n'><feTurbulence type='fractalNoise' baseFrequency='0.9' numOctaves='3' stitchTiles='stitch'/><feColorMatrix values='0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 0.9 -0.35'/></filter><rect width='100%' height='100%' filter='url(%23n)'/></svg>");
    background-size: 220px;
    mix-blend-mode: soft-light;
    opacity: 0.55;
  }
</style>
