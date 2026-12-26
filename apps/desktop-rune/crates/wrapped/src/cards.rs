use super::*;
use machines::Machines;
use report::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Card {
    Start,
    Families,
    MainModel,
    Spend,
    Machines,
    Launches,
    Handoffs,
    Hours,
    PromptsPerDay,
    Ranking,
    Agents,
    Away,
    LongestThread,
    Workday,
    Title,
    Finale,
}
impl Card {
    pub fn look(self) -> (i64, u32, u32, u32) {
        match self {
            Self::Start => (7000, 0xF3F0E8, 0x0E1015, 0x153CC6),
            Self::Families => (8000, 0x0F1117, 0xFFFFFF, 0xF08A5D),
            Self::MainModel => (8000, 0xE4E9F7, 0x10142A, 0xB4461F),
            Self::Spend => (9000, 0x082A20, 0xF7F3E8, 0x6EE7B7),
            Self::Machines => (9000, 0xFFD02E, 0x1A1300, 0x1B33D1),
            Self::Launches => (8500, 0x8FD3FF, 0x05203A, 0x1B33D1),
            Self::Handoffs => (9000, 0x04392C, 0xF6F1E1, 0x7CF3C2),
            Self::Hours => (8000, 0xFFF3E2, 0x191412, 0xC2410C),
            Self::PromptsPerDay => (7500, 0xB81D0C, 0xFFF6EC, 0xFFD9A0),
            Self::Ranking => (8000, 0x2B1166, 0xF7F2FF, 0xF5C2FF),
            Self::Agents => (8500, 0x153CC6, 0xFFFFFF, 0x7DE3FF),
            Self::Away => (9000, 0xBDF5D6, 0x06281D, 0x0A7A52),
            Self::LongestThread => (8000, 0xF2541B, 0x2A0B02, 0xFFF3E2),
            Self::Workday => (8500, 0xFFB8DA, 0x2B0A1E, 0xC4005F),
            Self::Title => (7500, 0x3D1BA8, 0xF6F1FF, 0xDDFB4B),
            Self::Finale => (5000, 0xD5C4FF, 0x1C1036, 0x3B1A9E),
        }
    }
    pub fn list(r: &Report, m: &Machines) -> Vec<Self> {
        use Card::*;
        [
            (Start, true),
            (Families, !r.leaders.is_empty()),
            (MainModel, r.models.is_some()),
            (Spend, r.spend.is_some()),
            (
                Machines,
                !m.list.is_empty()
                    && (m.disk
                        || m.list.len() > 1
                        || r.spend.as_ref().is_some_and(|s| s.top.is_some())),
            ),
            (Launches, !r.launches.is_empty()),
            (Handoffs, !r.handoffs.is_empty()),
            (Hours, r.hours.is_some()),
            (PromptsPerDay, r.trend.is_some()),
            (Ranking, ranking(r).is_some()),
            (Agents, r.peak.runs.len() >= 2 && r.away.is_none() && r.workday.is_none()),
            (Away, r.away.is_some()),
            (LongestThread, r.longest.is_some()),
            (Workday, r.workday.is_some()),
            (Title, true),
            (Finale, true),
        ]
        .into_iter()
        .filter_map(|(c, show)| show.then_some(c))
        .collect()
    }
}
pub(super) fn ranking(r: &Report) -> Option<&Rank> {
    r.ranks.iter().skip(1).find(|v| v.stat != Stat::Agents)
}
