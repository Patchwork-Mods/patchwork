// What needs what in the open profile, from its lockfile (the profile's
// `dependencies`, which lists every locked mod, the profile's own too, with
// the names of the mods that need each). Mods and dependencies go by name
// here, as `neededBy` does.
//
// A dependency is "for" the profile's own mods that need it, directly or
// through other dependencies; a mod "brings in" what it needs, and what
// that needs in turn, stopping at the profile's own mods, which are there
// in their own right.

import { state } from "./state.js";

/** The ties of each profile worked out so far, by its `dependencies`. */
const cache = new WeakMap();

function tiesOf(profile) {
  const deps = profile?.dependencies ?? [];
  let ties = cache.get(deps);
  if (ties) return ties;
  const own = new Set((profile?.mods ?? []).map((m) => m.name));
  const byName = new Map(deps.map((d) => [d.name, d]));
  // what each needs, leaving out replaced dependencies, which aren't
  // installed (their stand-in is listed as standing in for them instead)
  const needs = new Map();
  for (const d of deps) {
    if (d.replacedBy) continue;
    for (const n of d.neededBy) {
      if (!needs.has(n)) needs.set(n, []);
      needs.get(n).push(d.name);
    }
  }
  ties = { own, byName, needs };
  cache.set(deps, ties);
  return ties;
}

/** Whether `name` is one of the profile's own mods, rather than only a dependency. */
export const isOwn = (name, profile = state.profile) => tiesOf(profile).own.has(name);

/** What mod `name` needs itself. */
export const needsOf = (name, profile = state.profile) => tiesOf(profile).needs.get(name) ?? [];

/** What needs `name` itself: the profile's own mods and other dependencies. */
export const neededByOf = (name, profile = state.profile) => tiesOf(profile).byName.get(name)?.neededBy ?? [];

/** The dependencies the profile's mod `name` stands in for. */
export const standsInFor = (name, profile = state.profile) =>
  (profile?.dependencies ?? []).filter((d) => d.replacedBy === name).map((d) => d.name);

/**
 * What mod `name` brings in through what it needs, not counting what it
 * needs itself: the dependencies of its dependencies, and so on, up to the
 * profile's own mods.
 */
export function bringsIn(name, profile = state.profile) {
  const { own } = tiesOf(profile);
  const direct = needsOf(name, profile);
  const seen = new Set([name, ...direct]);
  const found = [];
  const queue = direct.filter((d) => !own.has(d));
  while (queue.length) {
    for (const d of needsOf(queue.shift(), profile)) {
      if (seen.has(d)) continue;
      seen.add(d);
      found.push(d);
      if (!own.has(d)) queue.push(d);
    }
  }
  return found;
}

/**
 * Which of the profile's own mods dependency `name` is there for, and the
 * dependencies it's needed through, as `{ mods, through }`.
 */
export function forMods(name, profile = state.profile) {
  const { own } = tiesOf(profile);
  const mods = new Set();
  const through = new Set();
  const seen = new Set([name]);
  const walk = (n) => {
    for (const by of neededByOf(n, profile)) {
      if (seen.has(by)) continue;
      seen.add(by);
      if (own.has(by)) mods.add(by);
      else {
        through.add(by);
        walk(by);
      }
    }
  };
  walk(name);
  return { mods: [...mods], through: [...through] };
}

/**
 * Everything tied to `names` (mods or dependencies): what they need and
 * bring in, and what they're needed by, up to the profile's own mods. For
 * marking what goes with the selection.
 */
export function relatedTo(names, profile = state.profile) {
  const related = new Set();
  for (const name of names) {
    for (const d of [...needsOf(name, profile), ...bringsIn(name, profile)]) related.add(d);
    const { mods, through } = forMods(name, profile);
    for (const n of [...mods, ...through]) related.add(n);
    for (const n of standsInFor(name, profile)) related.add(n);
    const replacedBy = tiesOf(profile).byName.get(name)?.replacedBy;
    if (replacedBy) related.add(replacedBy);
  }
  for (const name of names) related.delete(name);
  return related;
}

/**
 * What still needs mod `name` once `leaving` (names) are taken out of the
 * profile too: the mods and dependencies that would keep it installed as a
 * dependency. Only counts what something still in the profile needs.
 */
export function stillNeeding(name, leaving, profile = state.profile) {
  const gone = new Set(leaving);
  const { own } = tiesOf(profile);
  // whether `n` stays: a profile mod that isn't leaving, or a dependency
  // something that stays needs
  const stays = (n, seen) => {
    if (own.has(n)) return !gone.has(n);
    if (seen.has(n)) return false;
    seen.add(n);
    return neededByOf(n, profile).some((by) => stays(by, seen));
  };
  return neededByOf(name, profile).filter((by) => by !== name && stays(by, new Set([name])));
}
