<script lang="ts">
  import { facesUs } from '../lib/camera.svelte';

  /** Our own camera, live and as a mirror: what we look at, whether it is sent or not. */
  let { stream }: { stream: MediaStream } = $props();

  const show = (el: HTMLVideoElement, first: MediaStream) => {
    const play = (next: MediaStream) => {
      el.srcObject = next;
      void el.play().catch(() => {});
    };
    play(first);
    return { update: play, destroy: () => void (el.srcObject = null) };
  };
</script>

<!-- Only the side that faces us is a mirror: seen from behind it, writing would read backwards. -->
<video class:mirror={facesUs(stream)} muted autoplay playsinline data-testid="camera-own-picture" use:show={stream}></video>

<style>
  video {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  .mirror {
    transform: scaleX(-1);
  }
</style>
