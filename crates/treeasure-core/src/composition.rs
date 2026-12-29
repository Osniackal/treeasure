//! What a folder consists of, prepared for display as a bar of sections.

use std::cmp::Reverse;

use crate::kind::{Group, Kind};

/// With more kinds than this, telling their colors apart is hard, and groups are shown instead.
const MAX_SINGLE_KINDS: usize = 7;

/// A part of the files, picked by type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Group(Group),
    Kind(Kind),
}

impl Filter {
    pub fn matches(self, kind: Kind) -> bool {
        match self {
            Filter::Group(group) => kind.group() == group,
            Filter::Kind(own) => kind == own,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Filter::Group(group) => group.label(),
            Filter::Kind(kind) => kind.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub filter: Filter,
    pub size: u64,
}

/// Sizes by kind of file.
#[derive(Clone, Debug, Default)]
pub struct Composition {
    /// Largest first.
    kinds: Vec<(Kind, u64)>,
}

impl Composition {
    pub fn new(mut kinds: Vec<(Kind, u64)>) -> Self {
        kinds.sort_by_key(|(_, size)| Reverse(*size));
        Self { kinds }
    }

    pub fn total(&self) -> u64 {
        self.kinds.iter().map(|(_, size)| size).sum()
    }

    /// The sections of the whole folder, largest first: its kinds, or if there are many, their
    /// groups. Those can be looked into with [`Composition::kinds_of`].
    pub fn overview(&self) -> Vec<Section> {
        if self.kinds.len() <= MAX_SINGLE_KINDS {
            return self.kinds.iter().copied().map(section).collect();
        }
        let groups = Group::ALL.iter().map(|group| {
            let kinds = self.kinds.iter().filter(|(kind, _)| kind.group() == *group);
            Section { filter: Filter::Group(*group), size: kinds.map(|(_, size)| size).sum() }
        });
        let mut sections: Vec<_> = groups.filter(|section| section.size > 0).collect();
        sections.sort_by_key(|section| Reverse(section.size));
        sections
    }

    /// The sections of one group, largest first.
    pub fn kinds_of(&self, group: Group) -> Vec<Section> {
        let kinds = self.kinds.iter().copied();
        kinds.filter(|(kind, _)| kind.group() == group).map(section).collect()
    }

    pub fn contains(&self, filter: Filter) -> bool {
        self.kinds.iter().any(|(kind, _)| filter.matches(*kind))
    }
}

fn section((kind, size): (Kind, u64)) -> Section {
    Section { filter: Filter::Kind(kind), size }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_kinds_are_shown_directly() {
        let composition = Composition::new(vec![(Kind::Pdf, 10), (Kind::Music, 30)]);
        let expected = [(Kind::Music, 30), (Kind::Pdf, 10)].map(section);
        assert_eq!(composition.overview(), expected);
        assert!(composition.contains(Filter::Group(Group::Audio)));
        assert!(!composition.contains(Filter::Kind(Kind::LosslessAudio)));
    }

    #[test]
    fn many_kinds_are_grouped() {
        let kinds = Kind::ALL.iter().map(|kind| (*kind, 1 + *kind as u64)).collect();
        let composition = Composition::new(kinds);
        let overview = composition.overview();
        assert_eq!(overview.len(), Group::ALL.len());
        assert!(overview.is_sorted_by_key(|section| Reverse(section.size)));
        for Section { filter, size } in &overview {
            let Filter::Group(group) = filter else { panic!("{filter:?} is not a group") };
            let kinds = composition.kinds_of(*group);
            assert_eq!(kinds.len(), group.kinds().len());
            assert_eq!(kinds.iter().map(|section| section.size).sum::<u64>(), *size);
        }
        assert_eq!(overview.iter().map(|section| section.size).sum::<u64>(), composition.total());
    }
}
