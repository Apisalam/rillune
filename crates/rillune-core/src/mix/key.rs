use serde::{Deserialize, Serialize};

/// A musical key: the note it stands on, C first, and whether it is a minor one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub tonic: u8,
    pub minor: bool,
}
impl Key {
    /// The number a DJ knows it by: 8B is C major, 8A its relative, A minor. Keys whose
    /// numbers touch sound well together.
    pub fn camelot(self) -> (u8, char) {
        let major = if self.minor { (self.tonic + 3) % 12 } else { self.tonic };
        ((major * 7 + 7) % 12 + 1, if self.minor { 'A' } else { 'B' })
    }
    pub fn code(self) -> String {
        let (n, letter) = self.camelot();
        format!("{n}{letter}")
    }
    pub fn name(self) -> String {
        const NOTES: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
        format!("{} {}", NOTES[self.tonic as usize % 12], if self.minor { "minor" } else { "major" })
    }
    /// How far apart two keys are: 0 the same, 1 beside each other, up to 7.
    pub fn distance(self, other: Key) -> u8 {
        let ((a, x), (b, y)) = (self.camelot(), other.camelot());
        let round = a.abs_diff(b);
        round.min(12 - round) + u8::from(x != y)
    }
}
