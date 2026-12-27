//! Which partitions SMF 3 mods' resources go in. Their mods have no chunk
//! folders: SMF 3 works the layout out from what references what, and only
//! documents the rule it keeps to, that a resource can only use resources in
//! its own partition or a parent partition. This is patchwork's own take on
//! it (see [`place`]); copying in what a placed resource can't see is done
//! by the build.

use std::collections::{BTreeMap, HashMap, HashSet};

/// The partition every other one descends from (`super` in HITMAN 3).
pub const ROOT: &str = "chunk0";

/// How the game's partitions descend from each other, by archive name
/// (`chunkN`).
#[derive(Debug, Default)]
pub struct Tree {
    parents: HashMap<String, String>,
}

impl Tree {
    /// The tree a package definition describes: its `@partition` lines in
    /// order are `chunk0`, `chunk1` and so on, and each names its parent.
    pub fn parse(package_definition: &str) -> Self {
        let mut ids: HashMap<&str, String> = HashMap::new();
        let mut parents = HashMap::new();
        let lines = package_definition
            .lines()
            .filter_map(|line| line.trim().strip_prefix("@partition "));
        for (index, line) in lines.enumerate() {
            let field = |key: &str| line.split_whitespace().find_map(|f| f.strip_prefix(key));
            let id = format!("chunk{index}");
            if let Some(parent) = field("parent=").and_then(|p| ids.get(p)) {
                parents.insert(id.clone(), parent.clone());
            }
            if let Some(name) = field("name=") {
                ids.insert(name, id);
            }
        }
        Self { parents }
    }

    /// A partition's parent. One the package definition doesn't list is
    /// taken to hang off the root, and a language partition
    /// (`chunk1langfr`) off the partition it's for.
    fn parent<'a>(&'a self, partition: &'a str) -> Option<&'a str> {
        if let Some(parent) = self.parents.get(partition) {
            return Some(parent);
        }
        if let Some((base, _)) = partition.split_once("lang") {
            return Some(base);
        }
        (partition != ROOT).then_some(ROOT)
    }

    /// `partition`, its parent, and so on up to the root.
    pub fn ancestors<'a>(&'a self, partition: &'a str) -> Vec<&'a str> {
        let mut found = vec![partition];
        while let Some(parent) = self.parent(found[found.len() - 1]) {
            // A package definition whose parents go round in a circle.
            if found.contains(&parent) {
                break;
            }
            found.push(parent);
        }
        found
    }

    /// Whether resources in `from` can use ones in `home`.
    pub fn sees(&self, from: &str, home: &str) -> bool {
        self.ancestors(from).contains(&home)
    }

    fn depth(&self, partition: &str) -> usize {
        self.ancestors(partition).len()
    }

    /// The deepest partition both `a` and `b` can see.
    fn common(&self, a: &str, b: &str) -> String {
        let ours = self.ancestors(a);
        self.ancestors(b)
            .into_iter()
            .find(|p| ours.contains(p))
            .unwrap_or(ROOT)
            .to_owned()
    }

    /// The deepest partition that all of `partitions` can see.
    fn nearest<'a>(&self, partitions: impl IntoIterator<Item = &'a String>) -> String {
        let mut partitions = partitions.into_iter();
        let Some(first) = partitions.next() else {
            return ROOT.to_owned();
        };
        partitions.fold(first.clone(), |found, p| self.common(&found, p))
    }
}

/// Which partitions each of a mod's resources goes in. `added` gives what
/// each references, `homes` the partitions something already is in (the
/// game's live copies and what earlier mods staged), and `uses` what
/// something that isn't the mod's references.
///
/// A resource that's somewhere already replaces it in every partition it's
/// in. A new one goes in the deepest partition that everything of the mod's
/// that references it can see. One nothing of the mod's references goes in
/// the deepest partition from which everything it references can be seen,
/// counting what the mod's new resources it uses reference too.
/// If what it references is spread over partitions on different branches,
/// it goes where the most of what it uses, directly or not, can be seen:
/// SMF 3 picks the parent of a new brick's partition the same way. A brick
/// that sets another mission's brick as an external scene so goes with that
/// mission, rather than in the root with the whole mission copied in.
/// Whatever a resource can't see from where it ends up is for the build to
/// copy in.
pub fn place(
    tree: &Tree,
    added: &BTreeMap<u64, Vec<u64>>,
    homes: impl Fn(u64) -> Vec<String>,
    uses: impl Fn(u64) -> Vec<u64>,
) -> BTreeMap<u64, Vec<String>> {
    let mut placed: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for &hash in added.keys() {
        let found = homes(hash);
        if !found.is_empty() {
            placed.insert(hash, found);
        }
    }
    let placed_already: HashSet<u64> = placed.keys().copied().collect();
    let mut referrers: HashMap<u64, Vec<u64>> = HashMap::new();
    for (&from, references) in added {
        for &to in references {
            if to != from && added.contains_key(&to) {
                referrers.entry(to).or_default().push(from);
            }
        }
    }
    // How many of the resources `hash` uses, directly or not, each
    // partition has, then the partition that sees the most of them.
    let by_reach = |hash: u64| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut seen = HashSet::from([hash]);
        let mut stack = added[&hash].clone();
        while let Some(r) = stack.pop() {
            if !seen.insert(r) {
                continue;
            }
            let references = added.get(&r);
            if references.is_none() || placed_already.contains(&r) {
                for home in homes(r) {
                    *counts.entry(home).or_default() += 1;
                }
            }
            match references {
                Some(references) => stack.extend(references),
                None => stack.extend(uses(r)),
            }
        }
        let sees = |p: &str| -> usize {
            tree.ancestors(p)
                .iter()
                .map(|a| counts.get(*a).copied().unwrap_or(0))
                .sum()
        };
        counts
            .keys()
            .max_by_key(|p| (sees(p), tree.depth(p), std::cmp::Reverse(p.as_str())))
            .map_or_else(|| ROOT.to_owned(), Clone::clone)
    };
    let by_referrers = |placed: &BTreeMap<u64, Vec<String>>, hash: u64| {
        tree.nearest(
            referrers[&hash]
                .iter()
                .filter_map(|r| placed.get(r))
                .flatten(),
        )
    };
    // What `hash` and the mod's new resources it uses, directly or not,
    // reference outside them: an entity's TEMP has to go where what its
    // TBLU references can be seen too.
    let outside = |hash: u64| {
        let mut found = Vec::new();
        let mut seen = HashSet::from([hash]);
        let mut stack = added[&hash].clone();
        while let Some(r) = stack.pop() {
            if !seen.insert(r) {
                continue;
            }
            match added.get(&r) {
                Some(references) if !placed_already.contains(&r) => stack.extend(references),
                _ => found.push(r),
            }
        }
        found
    };
    let by_references = |hash: u64| {
        let sets: Vec<Vec<String>> = outside(hash)
            .into_iter()
            .map(&homes)
            .filter(|found| !found.is_empty())
            .collect();
        let mut candidates: Vec<&String> = sets.iter().flatten().collect();
        candidates.sort_by_key(|p| (std::cmp::Reverse(tree.depth(p)), p.as_str()));
        candidates.dedup();
        let sees_all = |from: &str| {
            sets.iter()
                .all(|found| found.iter().any(|home| tree.sees(from, home)))
        };
        if let Some(found) = candidates.into_iter().find(|c| sees_all(c)) {
            return found.clone();
        }
        by_reach(hash)
    };
    loop {
        let pending: Vec<u64> = added
            .keys()
            .filter(|h| !placed.contains_key(h))
            .copied()
            .collect();
        if pending.is_empty() {
            return placed;
        }
        let mut progress = false;
        for &hash in &pending {
            let from = referrers.get(&hash).map_or(&[][..], Vec::as_slice);
            let partition = if from.is_empty() {
                by_references(hash)
            } else if from.iter().all(|r| placed.contains_key(r)) {
                by_referrers(&placed, hash)
            } else {
                continue;
            };
            placed.insert(hash, vec![partition]);
            progress = true;
        }
        if !progress {
            // Resources that reference each other in a circle: one that
            // something placed already references goes where that can see
            // it, otherwise one goes by what it references.
            let some_placed = pending
                .iter()
                .find(|h| referrers[h].iter().any(|r| placed.contains_key(r)));
            let (hash, partition) = match some_placed {
                Some(&hash) => (hash, by_referrers(&placed, hash)),
                None => (pending[0], by_references(pending[0])),
            };
            placed.insert(hash, vec![partition]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// super (0) → base (1) → season (2) → paris (3), miami (4); base →
    /// legacy (5).
    fn tree() -> Tree {
        Tree::parse(
            "@partition name=super parent=none type=standard patchlevel=3\r\n\
             [assembly:/_pro/scenes/boot.entity].entitytemplate\r\n\
             @partition name=base parent=super type=standard patchlevel=3\r\n\
             @partition name=season parent=base type=standard patchlevel=3\r\n\
             @partition name=paris parent=season type=standard patchlevel=3\r\n\
             @partition name=miami parent=season type=addon patchlevel=3\r\n\
             @partition name=legacy parent=base type=standard patchlevel=3\r\n",
        )
    }

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_package_definition_gives_the_tree() {
        let tree = tree();
        assert_eq!(
            tree.ancestors("chunk3"),
            ["chunk3", "chunk2", "chunk1", "chunk0"]
        );
        assert_eq!(tree.ancestors("chunk5"), ["chunk5", "chunk1", "chunk0"]);
        // Ones it doesn't list hang off the root.
        assert_eq!(tree.ancestors("chunk9"), ["chunk9", "chunk0"]);
        assert_eq!(
            tree.ancestors("chunk3langfr"),
            ["chunk3langfr", "chunk3", "chunk2", "chunk1", "chunk0"]
        );
        assert!(tree.sees("chunk4", "chunk2"));
        assert!(!tree.sees("chunk4", "chunk3"));
        assert!(!tree.sees("chunk2", "chunk4"));
        assert_eq!(tree.common("chunk3", "chunk4"), "chunk2");
        assert_eq!(tree.common("chunk3", "chunk5"), "chunk1");
    }

    #[test]
    fn resources_are_placed_by_what_uses_them_and_what_they_use() {
        let tree = tree();
        let game: HashMap<u64, Vec<String>> = [
            (0xA, strings(&["chunk3"])),
            (0xB, strings(&["chunk4"])),
            (0xC, strings(&["chunk0"])),
            (0xD, strings(&["chunk3", "chunk4"])),
            (0xE, strings(&["chunk2"])),
        ]
        .into();
        let homes = |h: u64| game.get(&h).cloned().unwrap_or_default();
        let added: BTreeMap<u64, Vec<u64>> = [
            // Replaces the game's, in both its partitions, and uses a new
            // resource.
            (0xD, vec![0x1]),
            // So this goes where both can see it, despite using something
            // only Paris has.
            (0x1, vec![0xA]),
            // Nothing uses these: they go by what they use.
            (0x2, vec![0xA, 0xC]),
            // What it uses is in Paris and Miami, as much of each: it goes
            // with the first.
            (0x3, vec![0xA, 0xB]),
            (0x4, vec![0xC, 0x99]),
            (0x5, vec![]),
            // A circle, which something placed uses.
            (0xE, vec![0x6]),
            (0x6, vec![0x7]),
            (0x7, vec![0x6, 0xA]),
        ]
        .into();
        let placed = place(&tree, &added, homes, |_| Vec::new());
        let expected: BTreeMap<u64, Vec<String>> = [
            (0xD, strings(&["chunk3", "chunk4"])),
            (0x1, strings(&["chunk2"])),
            (0x2, strings(&["chunk3"])),
            (0x3, strings(&["chunk3"])),
            (0x4, strings(&["chunk0"])),
            (0x5, strings(&["chunk0"])),
            (0xE, strings(&["chunk2"])),
            (0x6, strings(&["chunk2"])),
            (0x7, strings(&["chunk2"])),
        ]
        .into();
        assert_eq!(placed, expected);
    }

    #[test]
    fn a_circle_nothing_else_uses_goes_by_what_it_uses() {
        let tree = tree();
        let added: BTreeMap<u64, Vec<u64>> = [(0x1, vec![0x2, 0xA]), (0x2, vec![0x1])].into();
        let homes = |h: u64| {
            if h == 0xA {
                strings(&["chunk5"])
            } else {
                Vec::new()
            }
        };
        let placed = place(&tree, &added, homes, |_| Vec::new());
        assert_eq!(placed[&0x1], ["chunk5"]);
        assert_eq!(placed[&0x2], ["chunk5"]);
    }

    #[test]
    fn one_using_more_than_one_branch_goes_where_it_sees_the_most() {
        let tree = tree();
        // 0xA is Paris's, and uses another of Paris's; 0xB is Miami's.
        let game: HashMap<u64, (Vec<String>, Vec<u64>)> = [
            (0xA, (strings(&["chunk3"]), vec![0xA1])),
            (0xA1, (strings(&["chunk3"]), vec![0xC])),
            (0xB, (strings(&["chunk4"]), vec![0xC])),
            (0xC, (strings(&["chunk0"]), vec![])),
        ]
        .into();
        let homes = |h: u64| game.get(&h).map(|g| g.0.clone()).unwrap_or_default();
        let uses = |h: u64| game.get(&h).map(|g| g.1.clone()).unwrap_or_default();
        let added: BTreeMap<u64, Vec<u64>> = [
            (0x1, vec![0xB, 0xA]),
            // A TEMP that uses only what everything sees, and its TBLU,
            // which uses Miami's: both go in Miami.
            (0x2, vec![0xC, 0x3]),
            (0x3, vec![0xB]),
        ]
        .into();
        let placed = place(&tree, &added, homes, uses);
        assert_eq!(placed[&0x1], ["chunk3"]);
        assert_eq!(placed[&0x2], ["chunk4"]);
        assert_eq!(placed[&0x3], ["chunk4"]);
    }
}
