//! Every level has machines of its own. The game calls the mod for one level at a time; each hook
//! says which one with [`enter`], and `state()` and the like then are that level's.
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use mod_api::{Host, HostSide, LevelDimension, LevelKey};

/// How many levels can have machines: the game's three, and those of data packs and other mods.
const LEVELS: usize = 16;
/// With one more for levels past that, where machines stand still.
pub const SLOTS: usize = LEVELS + 1;

/// The levels past the game's three, in the order they were met.
static OTHERS: Mutex<Vec<LevelKey>> = Mutex::new(Vec::new());

thread_local! {
    static NOW: Cell<usize> = const { Cell::new(0) };
}

/// Goes back to the level before it when dropped: levels call into each other through portals.
#[must_use]
pub struct Level(usize);

impl Drop for Level {
    fn drop(&mut self) {
        NOW.set(self.0);
    }
}

fn index(level: LevelDimension) -> usize {
    match level {
        LevelDimension::Overworld => 0,
        LevelDimension::Nether => 1,
        LevelDimension::End => 2,
        other => {
            let key = other.key();
            let mut others = OTHERS.lock().unwrap_or_else(|e| e.into_inner());
            let at = others.iter().position(|k| *k == key).unwrap_or_else(|| {
                if others.len() < LEVELS - 3 {
                    others.push(key);
                    return others.len() - 1;
                }
                LEVELS - 3
            });
            at + 3
        }
    }
}

pub fn named(id: &str) -> LevelDimension {
    LevelDimension::of_level(LevelKey::parse(id).unwrap_or(LevelKey::OVERWORLD))
}

pub fn enter(level: LevelDimension) -> Level {
    Level(NOW.replace(index(level)))
}

/// The level `host` has in place.
pub fn at<H: Host + ?Sized>(host: &H) -> Level {
    enter(named(host.dimension()))
}

pub fn at_side(host: &HostSide<'_>) -> Level {
    match host {
        HostSide::Client(host) => at(&**host),
        HostSide::Server(host) => at(&**host),
    }
}

/// Where the client was on its last tick.
static CLIENT: AtomicUsize = AtomicUsize::new(0);

/// Called on every client tick, in the client's own level.
pub fn note_client() {
    CLIENT.store(NOW.get(), Ordering::Relaxed);
}

/// The client's level, for particles: they are not told where they are.
pub fn client() -> Level {
    Level(NOW.replace(CLIENT.load(Ordering::Relaxed)))
}

/// Whether machines work in the current level.
pub fn runs() -> bool {
    NOW.get() < LEVELS
}

/// Calls `f` once for every level there can be.
pub fn each(mut f: impl FnMut()) {
    for level in 0..LEVELS {
        let _level = Level(NOW.replace(level));
        f();
    }
}

/// One `T` for each level.
pub struct PerLevel<T>([Mutex<T>; SLOTS]);

impl<T> PerLevel<T> {
    pub const fn new(values: [Mutex<T>; SLOTS]) -> Self {
        Self(values)
    }

    pub fn here(&self) -> &Mutex<T> {
        &self.0[NOW.get()]
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.here().lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<T: Default> Default for PerLevel<T> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Mutex::default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_keep_apart_and_nest() {
        let values: PerLevel<i32> = PerLevel::default();
        *values.lock() = 1;
        {
            let _nether = enter(LevelDimension::Nether);
            assert_eq!(*values.lock(), 0);
            *values.lock() = 2;
            {
                let _end = enter(named("minecraft:the_end"));
                assert_eq!(*values.lock(), 0);
            }
            assert_eq!(*values.lock(), 2);
            let _other = enter(named("some:pack"));
            assert!(runs());
            assert_eq!(*values.lock(), 0);
        }
        assert_eq!(*values.lock(), 1);
        let mut seen = 0;
        each(|| seen += *values.lock());
        assert_eq!(seen, 3);
        for i in 0..LEVELS {
            let _more = enter(named(&format!("some:pack_{i}")));
        }
        let _full = enter(named("some:one_too_many"));
        assert!(!runs());
    }
}
