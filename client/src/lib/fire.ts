// The fire drawn in letters, five lines of nine: in the middle of a voice channel
// (VoiceStage.svelte) and in the crucible in which items are fused (Crucible.svelte).

const LOGS = ' ==###== ';
const fire = (...frames: string[][]) => frames.map((f) => [...f, LOGS].join('\n'));

/** It only glows. */
export const EMBERS = fire(['         ', '         ', '         ', '   .,.   '])[0];
/** It burns low, three pictures in turn. */
export const LOW = fire(
  ['         ', '         ', '    )    ', '   (|/   '],
  ['         ', '         ', '   (     ', '   \\|)   '],
  ['         ', '         ', '    ,    ', '   (|)   '],
);
/** It burns high, three pictures in turn. */
export const HIGH = fire(
  ['    )    ', '   ( )   ', '  ) ( (  ', ' ( \\|/ ) '],
  ['   (     ', '   ) )   ', '  ( ) )  ', ' ) \\|/ ( '],
  ['     )   ', '  ( (    ', ' ( ) ( ) ', '  )\\|/(  '],
);
