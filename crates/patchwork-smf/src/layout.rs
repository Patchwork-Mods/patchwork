//! Which partitions SMF 3 mods' resources go in. Their mods have no chunk
//! folders: SMF 3 works the layout out from what references what, and only
//! documents the rule it keeps to, that a resource can only use resources in
//! its own partition or a parent partition. This is patchwork's own take on
//! it (see [`place`]); copying in what a placed resource can't see is done
//! by the build.

use std::collections::{BTreeMap, HashMap};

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
/// each references, and `homes` the partitions something already is in
/// (the game's live copies and what earlier mods staged).
///
/// A resource that's somewhere already replaces it in every partition it's
/// in. A new one goes in the deepest partition that everything of the mod's
/// that references it can see. One nothing of the mod's references goes in
/// the deepest partition from which everything it references can be seen,
/// or, if what it references is spread over partitions on different
/// branches, the deepest one they can all see. Whatever a resource can't
/// see from where it ends up is for the build to copy in.
pub fn place(
    tree: &Tree,
    added: &BTreeMap<u64, Vec<u64>>,
    homes: impl Fn(u64) -> Vec<String>,
) -> BTreeMap<u64, Vec<String>> {
    let mut placed: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for &hash in added.keys() {
        let found = homes(hash);
        if !found.is_empty() {
            placed.insert(hash, found);
        }
    }
    let mut referrers: HashMap<u64, Vec<u64>> = HashMap::new();
    for (&from, references) in added {
        for &to in references {
            if to != from && added.contains_key(&to) {
                referrers.entry(to).or_default().push(from);
            }
        }
    }
    let by_referrers = |placed: &BTreeMap<u64, Vec<String>>, hash: u64| {
        tree.nearest(
            referrers[&hash]
                .iter()
                .filter_map(|r| placed.get(r))
                .flatten(),
        )
    };
    let by_references = |hash: u64| {
        let sets: Vec<Vec<String>> = added[&hash]
            .iter()
            .filter(|r| !added.contains_key(r))
            .map(|&r| homes(r))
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
        let shallowest = sets
            .iter()
            .filter_map(|found| found.iter().min_by_key(|p| tree.depth(p)));
        tree.nearest(shallowest)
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
            (0x3, vec![0xA, 0xB]),
            (0x4, vec![0xC, 0x99]),
            (0x5, vec![]),
            // A circle, which something placed uses.
            (0xE, vec![0x6]),
            (0x6, vec![0x7]),
            (0x7, vec![0x6, 0xA]),
        ]
        .into();
        let placed = place(&tree, &added, homes);
        let expected: BTreeMap<u64, Vec<String>> = [
            (0xD, strings(&["chunk3", "chunk4"])),
            (0x1, strings(&["chunk2"])),
            (0x2, strings(&["chunk3"])),
            (0x3, strings(&["chunk2"])),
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
        let placed = place(&tree, &added, homes);
        assert_eq!(placed[&0x1], ["chunk5"]);
        assert_eq!(placed[&0x2], ["chunk5"]);
    }
}
