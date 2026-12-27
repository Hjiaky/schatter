// Which video codec a picture of ours is sent in (a shared screen, a camera): what the browser
// encodes, what the server offers and what everyone watching can show, brought together.

import { type Encoding, isLayer, type Layer } from './layers';

/** How a video codec is told apart when asking who can show it: `VP8`, or `H264 4d00 1` (profile, packetization mode). */
export function codecKey(name: string, fmtp = ''): string {
  if (name.toUpperCase() !== 'H264') return name.toUpperCase();
  const profile = /profile-level-id=([0-9a-f]{4})/i.exec(fmtp)?.[1].toLowerCase() ?? '4200';
  const mode = /packetization-mode=(\d)/i.exec(fmtp)?.[1] ?? '0';
  return `H264 ${profile} ${mode}`;
}

/**
 * Put the payload types of the codecs `keys` (best first) at the front of the m-line `mid`.
 * A browser sends the first codec of the other side's list that it can encode; what it says
 * in its own answer does not change that. (Chromium 157: an answer listing H.264 alone was
 * followed by VP8, the first in the offer.)
 */
export function preferPayloads(sdp: string, mid: string, keys: string[]): string {
  const parts = splitSdp(sdp);
  const at = parts.findIndex((part, i) => i > 0 && midOf(part) === mid);
  const line = at < 0 ? null : /^m=video \S+ \S+ ([^\r\n]+)/.exec(parts[at]);
  if (!line || !keys.length) return sdp;
  const section = parts[at];
  const all = line[1].trim().split(/\s+/);
  const place = (pt: string) => {
    const name = new RegExp(`^a=rtpmap:${pt} ([^/\\s]+)/`, 'm').exec(section)?.[1] ?? '';
    const fmtp = new RegExp(`^a=fmtp:${pt} ([^\\r\\n]*)`, 'm').exec(section)?.[1] ?? '';
    const i = keys.indexOf(codecKey(name, fmtp));
    return i < 0 ? keys.length : i;
  };
  // The sort keeps the order of everything that is not asked for.
  const sorted = [...all].sort((a, b) => place(a) - place(b));
  parts[at] = section.replace(line[0], line[0].slice(0, line[0].length - line[1].length) + sorted.join(' '));
  return parts.join('\r\n');
}

/** H.264 profiles by how much picture they get out of a bitrate: High, Main, the baselines, anything else last. */
export function h264Rank(fmtp = ''): number {
  const profile = /profile-level-id=([0-9a-f]{2})/i.exec(fmtp)?.[1].toLowerCase() ?? '42';
  return profile === '64' ? 3 : profile === '4d' ? 2 : profile === '42' ? 1 : 0;
}

/** Split an SDP into its session part and m-sections (joined again with CRLF). */
function splitSdp(sdp: string): string[] {
  return sdp.split(/\r?\n(?=m=)/);
}

const midOf = (section: string) => /^a=mid:([^\r\n]+)/m.exec(section)?.[1].trim();

/** Whether the m-section with `mid` offers the given video codec. */
export function offersCodec(sdp: string, mid: string, codec: string): boolean {
  const section = splitSdp(sdp).find((part, i) => i > 0 && midOf(part) === mid);
  return !!section && new RegExp(`^a=rtpmap:\\d+ ${codec}/90000`, 'im').test(section);
}

export type VideoName = 'VP8' | 'H264';
const both = (first: VideoName): VideoName[] => (first === 'H264' ? ['H264', 'VP8'] : ['VP8', 'H264']);

/**
 * What a server says a viewer can show (`screen_codecs`, `camera_codecs`), as `codecKey`s.
 */
export function accepted(accepts: string[]): Set<string> {
  return new Set(
    accepts.map((a) => {
      const [name, id = '', mode = '0'] = a.split(' ');
      return codecKey(name, `profile-level-id=${id};packetization-mode=${mode}`);
    }),
  );
}

/**
 * The video codecs a picture of ours may be sent in, best first, as `codecKey`s: `first` in every
 * form this browser encodes and every viewer so far can show (`accepts`, null while nobody had
 * trouble), then the other one.
 *
 * H.264 comes in profiles. The better ones (High, then Main) get more picture out of the same
 * bitrate, but not every viewer can show them: a browser that decodes without the graphics card
 * takes Main at most, some take only the baseline. So the best one is tried, and a server that
 * knows how (`codecs`) says when a viewer cannot show it.
 */
export function videoOrder(first: VideoName, accepts: Set<string> | null): string[] {
  const caps = RTCRtpSender.getCapabilities?.('video')?.codecs ?? [];
  const keys: string[] = [];
  for (const name of both(first)) {
    const mine = caps.filter((c) => c.mimeType.toLowerCase() === `video/${name}`.toLowerCase());
    // The sort keeps the browser's order among equals.
    if (name === 'H264') mine.sort((a, b) => h264Rank(b.sdpFmtpLine) - h264Rank(a.sdpFmtpLine));
    for (const c of mine) {
      const key = codecKey(name, c.sdpFmtpLine);
      if ((!accepts || accepts.has(key)) && !keys.includes(key)) keys.push(key);
    }
  }
  return keys;
}

/**
 * What is left once a viewer said what it can show, or null when there is nothing to do: starting
 * again would send the same as before, or nothing is left that this browser can send (that viewer
 * cannot be helped, and the others keep their picture).
 */
export function narrowed(first: VideoName, before: Set<string> | null, theirs: Set<string>): Set<string> | null {
  const now = before ? new Set([...before].filter((key) => theirs.has(key))) : theirs;
  return (before && now.size === before.size) || videoOrder(first, now).length === 0 ? null : now;
}

/**
 * Answer with exactly one video codec, the one picked, or the other if the server or a viewer
 * cannot take it. Which one is sent is decided by the order of the server's list
 * (`preferPayloads`); this keeps the answer in line with it. Falls back to the browser's default
 * order if anything is unusual. `ranked`: the server lists `codecs`.
 */
export function preferCodec(
  tr: RTCRtpTransceiver,
  offerSdp: string,
  mid: string,
  first: VideoName,
  accepts: Set<string> | null,
  ranked: boolean,
): void {
  if (typeof tr.setCodecPreferences !== 'function') return;
  const helpers = new Set(['video/rtx', 'video/red', 'video/ulpfec', 'video/flexfec-03']);
  const order = (caps: RTCRtpCapabilities | null) => {
    const all = caps?.codecs ?? [];
    for (const name of both(first)) {
      if (!offersCodec(offerSdp, mid, name)) continue;
      const main = all.filter(
        (c) =>
          c.mimeType.toLowerCase() === `video/${name}`.toLowerCase() &&
          (!accepts || accepts.has(codecKey(name, c.sdpFmtpLine))),
      );
      if (!main.length) continue;
      // The sort keeps the browser's order among equals.
      if (name === 'H264' && ranked) main.sort((a, b) => h264Rank(b.sdpFmtpLine) - h264Rank(a.sdpFmtpLine));
      return [...main, ...all.filter((c) => helpers.has(c.mimeType.toLowerCase()))];
    }
    return null;
  };
  for (const caps of [RTCRtpReceiver.getCapabilities?.('video'), RTCRtpSender.getCapabilities?.('video')]) {
    const list = order(caps ?? null);
    if (!list) continue;
    try {
      tr.setCodecPreferences(list);
      return;
    } catch {
      /* try the other capability set, then leave the default */
    }
  }
}

/** H.264 only when a hardware encoder does the work, otherwise VP8. */
export async function pickCodec(width: number, height: number, bitrate: number, framerate: number): Promise<VideoName> {
  try {
    const mc = navigator.mediaCapabilities;
    if (!mc?.encodingInfo) return 'VP8';
    const info = await mc.encodingInfo({
      type: 'webrtc',
      video: { contentType: 'video/H264', width, height, bitrate, framerate },
    } as MediaEncodingConfiguration);
    return info.supported && info.powerEfficient ? 'H264' : 'VP8';
  } catch {
    return 'VP8';
  }
}

/**
 * A browser may never answer a change of parameters whose slot the server takes away under it
 * (Chromium 159, of several sizes): what waits for its turn after it is not to wait for good.
 */
const answered = (change: Promise<void>) => Promise.race([change, new Promise<void>((done) => setTimeout(done, 3000))]);

/**
 * Of the sizes we offered to send, those this sender has: none where the browser answered the server's
 * offer without them. It then sends its picture as it is, whichever size anyone looks at.
 */
export function sizesOf(sender: RTCRtpSender | undefined, offered: Layer[]): Layer[] {
  return offered.length && (sender?.getParameters().encodings?.length ?? 0) > 1 ? offered : [];
}

/**
 * Sets how a picture of ours is sent: `how` says it for each size the slot asks for, or for the one
 * there is, which is the high one. `more` changes what holds for all of them.
 */
export async function setEncodings(sender: RTCRtpSender, how: (layer: Layer) => Encoding, more?: (params: RTCRtpSendParameters) => void): Promise<void> {
  const set = async (plain: boolean) => {
    const params = sender.getParameters();
    if (!params.encodings?.length) return;
    const several = params.encodings.length > 1;
    for (const encoding of params.encodings as (RTCRtpEncodingParameters & { scalabilityMode?: string })[]) {
      const want = how(several && isLayer(encoding.rid) ? encoding.rid : 'h');
      encoding.maxBitrate = want.maxBitrate;
      encoding.maxFramerate = want.maxFramerate;
      if (several) encoding.active = want.active;
      // Left alone where it was never set: a browser that knows nothing of it is told nothing.
      if (several || want.scaleResolutionDownBy !== 1 || encoding.scaleResolutionDownBy !== undefined) {
        encoding.scaleResolutionDownBy = want.scaleResolutionDownBy;
      }
      // Of several, Chromium makes each in three rates one could be thinned out by. Nobody thins
      // them out here, and it costs sharpness: a picture is as it is when there is only one.
      if (several && !plain) encoding.scalabilityMode = 'L1T1';
    }
    more?.(params);
    await answered(sender.setParameters(params));
  };
  try {
    await set(false);
  } catch (err) {
    // A browser that does not know that word refuses all of it.
    if (sender.getParameters().encodings.length < 2) throw err;
    await set(true);
  }
}
