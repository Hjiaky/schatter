<script lang="ts">
  import type { Snippet } from 'svelte';

  // A word that needs explaining: dotted underline, the explanation on hover, on keyboard focus
  // and on tap. The look is `.term` and `.tip` in controls.css; here is only where the tip stands.
  let { tip, children }: { tip: string; children: Snippet } = $props();

  const id = $props.id();
  let open = $state(false);
  let term = $state<HTMLButtonElement>();
  let box = $state<HTMLSpanElement>();
  let at = $state({ left: 0, top: 0 });

  // Fixed to the window, so a scrolling dialog cannot cut it off: under the term, above it where
  // there is no room below, and never past the window's sides. It follows the term when the page
  // scrolls: focus by keyboard scrolls a term into view after it has opened.
  function place() {
    if (!open || !term || !box) return;
    const edge = 8;
    const t = term.getBoundingClientRect();
    const b = box.getBoundingClientRect();
    at = {
      left: Math.max(edge, Math.min(t.left, window.innerWidth - b.width - edge)),
      top: t.bottom + b.height + edge > window.innerHeight ? Math.max(edge, t.top - b.height) : t.bottom,
    };
  }
  $effect(place);

  const close = () => (open = false);

  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !open) return;
    // Closes the explanation, not the dialog around it.
    e.stopPropagation();
    e.preventDefault();
    open = false;
  }
</script>

<svelte:window
  onscrollcapture={place}
  onresize={place}
  onpointerdown={(e) => {
    if (!term?.contains(e.target as Node) && !box?.contains(e.target as Node)) open = false;
  }}
/>

<!-- One element for the pointer: moving from the term onto its explanation keeps it open. -->
<span
  role="presentation"
  onpointerenter={(e) => e.pointerType === 'mouse' && (open = true)}
  onpointerleave={(e) => e.pointerType === 'mouse' && document.activeElement !== term && (open = false)}
  ><button
    bind:this={term}
    type="button"
    class="term"
    aria-describedby={id}
    aria-expanded={open}
    onfocus={() => (open = true)}
    onblur={close}
    onclick={() => (open = true)}
    onkeydown={onKey}>{@render children()}</button
  ><span bind:this={box} {id} role="tooltip" class="float tip" class:open style:left="{at.left}px" style:top="{at.top}px"
    >{tip}</span
  ></span
>
