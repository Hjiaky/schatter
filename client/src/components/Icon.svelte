<script lang="ts" module>
  const paths = {
    hash: 'M4 9h16M4 15h16M10 3 8 21M16 3l-2 18',
    speaker: 'M11 5 6 9H3v6h3l5 4V5zM15.5 8.8a4.6 4.6 0 0 1 0 6.4M18.3 6a8.5 8.5 0 0 1 0 12',
    mic: 'M9 5a3 3 0 0 1 6 0v6a3 3 0 0 1-6 0V5zM5 11a7 7 0 0 0 14 0M12 18v3.5',
    'mic-off': 'M9 5a3 3 0 0 1 6 0v6a3 3 0 0 1-6 0V5zM5 11a7 7 0 0 0 14 0M12 18v3.5M3.5 3.5l17 17',
    headphones: 'M4 15v-3a8 8 0 0 1 16 0v3M4 15.5A1.5 1.5 0 0 1 5.5 14H7v6H5.5A1.5 1.5 0 0 1 4 18.5v-3zM20 15.5a1.5 1.5 0 0 0-1.5-1.5H17v6h1.5a1.5 1.5 0 0 0 1.5-1.5v-3z',
    'headphones-off': 'M4 15v-3a8 8 0 0 1 16 0v3M4 15.5A1.5 1.5 0 0 1 5.5 14H7v6H5.5A1.5 1.5 0 0 1 4 18.5v-3zM20 15.5a1.5 1.5 0 0 0-1.5-1.5H17v6h1.5a1.5 1.5 0 0 0 1.5-1.5v-3zM3.5 3.5l17 17',
    hangup: 'M2.5 14.5c5.3-5 13.7-5 19 0l-2.3 2.6-3.7-1.6v-2.7c-2.3-.7-4.7-.7-7 0v2.7l-3.7 1.6-2.3-2.6z',
    sliders: 'M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1M13 6a2 2 0 1 0 4 0 2 2 0 0 0-4 0zM7 12a2 2 0 1 0 4 0 2 2 0 0 0-4 0zM15 18a2 2 0 1 0 4 0 2 2 0 0 0-4 0z',
    plus: 'M12 5v14M5 12h14',
    chevron: 'M6 9.5l6 6 6-6',
    users: 'M5.5 8a3.5 3.5 0 1 0 7 0 3.5 3.5 0 0 0-7 0zM2.5 20a6.5 6.5 0 0 1 13 0M15.5 5a3 3 0 0 1 0 6M17.5 14.3a5.5 5.5 0 0 1 4 5.7',
    menu: 'M4 6h16M4 12h16M4 18h16',
    more: 'M5 11.2a.8.8 0 1 0 0 1.6.8.8 0 0 0 0-1.6zM12 11.2a.8.8 0 1 0 0 1.6.8.8 0 0 0 0-1.6zM19 11.2a.8.8 0 1 0 0 1.6.8.8 0 0 0 0-1.6z',
    x: 'M6 6l12 12M18 6 6 18',
    copy: 'M9 11a2 2 0 0 1 2-2h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2v-7zM5 15V6a2 2 0 0 1 2-2h8',
    warning: 'M12 3.5 2.5 20h19L12 3.5zM12 10v4.5M12 17.2v.3',
    trash: 'M4 7h16M9 7V4h6v3M6.5 7l1 13h9l1-13',
    archive: 'M4 5h16v4H4zM5.5 9v10h13V9M10 13h4',
    unarchive: 'M4 5h16v4H4zM5.5 9v10h13V9M12 17v-5M9.5 14.5 12 12l2.5 2.5',
    download: 'M12 4v11M7 11l5 5 5-5M5 20h14',
    play: 'M7 5v14l12-7L7 5z',
    upload: 'M12 16V5M7 9l5-5 5 5M5 20h14',
    chat: 'M4 5.5A1.5 1.5 0 0 1 5.5 4h13A1.5 1.5 0 0 1 20 5.5v9a1.5 1.5 0 0 1-1.5 1.5H10l-4.5 4v-4h0A1.5 1.5 0 0 1 4 14.5v-9z',
    send: 'M4 12 20 4l-6 16-3-7-7-1z',
    screen: 'M4 5h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM8 21h8M12 17v4',
    camera: 'M4 7h10a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1zM15 11l6-3.5v9L15 13',
    turn: 'M4 9a8 8 0 0 1 14-2.5L20 9M20 4v5h-5M20 15a8 8 0 0 1-14 2.5L4 15M4 20v-5h5',
    expand: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5',
    tiles: 'M4 5h7v14H4zM13 5h7v14h-7z',
    popout: 'M14 4h6v6M20 4l-8 8M18 14v6H4V6h6',
    popin: 'M20 4l-8 8M12 6v6h6M18 15v5H4V6h5',
    eye: 'M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
    'eye-off': 'M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM3.5 3.5l17 17',
    music: 'M9 18V6l10-2v12M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM19 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z',
    'speaker-off': 'M11 5 6 9H3v6h3l5 4V5zM16 9.5l5 5M21 9.5l-5 5',
    lock: 'M7 11V8a5 5 0 0 1 10 0v3M6 11h12a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1z',
    'lock-open': 'M7 11V8a5 5 0 0 1 9.6-2M6 11h12a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1z',
    reply: 'M9 7 4 12l5 5M4 12h10a6 6 0 0 1 6 6v1',
    smile: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8.5 14a4 4 0 0 0 7 0M9 9.5v.5M15 9.5v.5',
    pencil: 'M4 20l1-4L16 5l3 3L8 19l-4 1zM14 7l3 3',
    timer: 'M12 21a8 8 0 1 0 0-16 8 8 0 0 0 0 16zM12 9v4l2.5 2.5M10 2.5h4',
    clip: 'M20 11.5 12 19.5a5 5 0 0 1-7-7l8.5-8.5a3.3 3.3 0 0 1 4.7 4.7L9.5 17a1.7 1.7 0 0 1-2.4-2.4l7.5-7.5',
    file: 'M6 3h8l5 5v12a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM14 3v5h5',
    gamepad:
      'M7 7h10a5 5 0 0 1 5 5v1a3.5 3.5 0 0 1-6.3 2.1L14.5 14h-5l-1.2 1.1A3.5 3.5 0 0 1 2 13v-1a5 5 0 0 1 5-5zM7.5 9.5v4M5.5 11.5h4M15.5 10.5h.01M17.5 12.5h.01',
    minus: 'M5 12h14',
    left: 'M14.5 6l-6 6 6 6',
    right: 'M9.5 6l6 6-6 6',
    external: 'M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5',
    case: 'M4 8.5 12 4.5l8 4v7.5l-8 4-8-4V8.5zM4 8.5l8 4 8-4M12 12.5V20',
    format: 'M5 19 12 5l7 14M7.8 13.5h8.4',
    bell: 'M6 16v-5a6 6 0 0 1 12 0v5l1.5 2h-15L6 16zM10 20.5a2 2 0 0 0 4 0',
    check: 'M5 12.5l4.5 4.5L19 7.5',
  } as const;
  export type IconName = keyof typeof paths;
  /** Every icon there is, for the specimen page. */
  export const iconNames = Object.keys(paths) as IconName[];
</script>

<script lang="ts">
  let { name, size = 18 }: { name: IconName; size?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.6"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path d={paths[name]} />
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
</style>
