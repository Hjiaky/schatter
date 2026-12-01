// The games this client ships: each a module built from `games/<id>`, named
// in invitations by `name` and by the SHA-256 of its bytes. A new game is a
// line here, its module beside this file (`session.svelte.ts` loads it) and
// its words in the locales (`games.name.<id>` and the keys beside it).

export interface GameInfo {
  /** Its directory under `games/`, and its key in the locales. */
  id: 'pool' | 'schrottdrift';
  /** As an invitation names it. */
  name: string;
  /** How many may play: an invitation says how many will. */
  seats: { min: number; max: number };
}

export const GAMES: readonly GameInfo[] = [
  { id: 'pool', name: 'Pool', seats: { min: 2, max: 2 } },
  { id: 'schrottdrift', name: 'Schrottdrift', seats: { min: 2, max: 8 } },
];

export type GameId = GameInfo['id'];

export const gameById = (id: string): GameInfo | undefined => GAMES.find((g) => g.id === id);

/** The module of each game, by its SHA-256, once loaded. */
export type Hashes = Partial<Record<GameId, string>>;
