//! Every settings page, in sidebar order, including the ones other crates fill.

use t3_ui::Icon;

pub struct Section {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: Icon,
}

const fn section(id: &'static str, label: &'static str, icon: Icon) -> Section {
    Section { id, label, icon }
}

pub struct Group {
    pub heading: &'static str,
    /// Set apart by space alone. Screen readers still hear the heading.
    pub quiet: bool,
    pub sections: &'static [Section],
}

pub const GROUPS: &[Group] = &[
    Group {
        heading: "Preferences",
        quiet: true,
        sections: &[
            section("general", "General", Icon::Settings2),
            section("appearance", "Appearance", Icon::Palette),
            section("chat", "Chat", Icon::MessageSquareText),
            section("diffs", "Diffs & pull requests", Icon::FileDiff),
            section("keybindings", "Keybindings", Icon::Keyboard),
            section("voice", "Voice", Icon::Mic),
            section("snap-shot", "SnapShots", Icon::Scan),
            section("pet", "Desktop pet", Icon::PawPrint),
            section("drift", "Drift", Icon::AudioLines),
        ],
    },
    Group {
        heading: "Agents",
        quiet: false,
        sections: &[
            section("providers", "Providers", Icon::Bot),
            section("tools", "Tools", Icon::Plug),
            section("threads", "Threads", Icon::MessagesSquare),
            section("browser", "Browser", Icon::Globe),
            section("devices", "Devices", Icon::Smartphone),
            section("scheduled-tasks", "Scheduled tasks", Icon::CalendarClock),
        ],
    },
    Group {
        heading: "Code",
        quiet: false,
        sections: &[
            section("projects", "Projects", Icon::PanelsTopLeft),
            section("source-control", "Source control & issues", Icon::GitBranch),
            section("worktrees", "Worktrees", Icon::FolderTree),
        ],
    },
    Group {
        heading: "Connections",
        quiet: false,
        sections: &[
            section("connections", "Environments", Icon::Server),
            section("access", "Sharing & access", Icon::ShieldCheck),
            section("secrets", "Secrets", Icon::KeyRound),
        ],
    },
    Group {
        heading: "More",
        quiet: true,
        sections: &[
            section("maintenance", "Maintenance", Icon::Wrench),
            section("labs", "Labs", Icon::FlaskConical),
            section("about", "About", Icon::Info),
            section("archived", "Archive", Icon::Archive),
        ],
    },
];

/// Pages opened from another page rather than from the sidebar, with the page they belong to.
const DETAILS: &[(Section, &str)] = &[
    (section("diagnostics", "Diagnostics", Icon::Wrench), "maintenance"),
    (section("open-source-licenses", "Open source licenses", Icon::Info), "about"),
];

/// Old names that links and commands may still use.
pub fn canonical(id: &str) -> &str {
    match id {
        "integrations" => "browser",
        "storage" => "maintenance",
        "beta" => "labs",
        id => id,
    }
}

pub fn find(id: &str) -> Option<&'static Section> {
    let id = canonical(id);
    let listed = GROUPS.iter().flat_map(|group| group.sections);
    listed.chain(DETAILS.iter().map(|(section, _)| section)).find(|section| section.id == id)
}

/// The sidebar entry that stays selected while `id` is open.
pub fn parent(id: &str) -> Option<&'static Section> {
    let id = canonical(id);
    DETAILS.iter().find(|(section, _)| section.id == id).and_then(|(_, parent)| find(parent))
}

/// Pages about this device, which no environment or project choice changes.
pub fn is_device_only(id: &str) -> bool {
    const DEVICE: [&str; 11] = [
        "general",
        "appearance",
        "chat",
        "diffs",
        "snap-shot",
        "pet",
        "drift",
        "connections",
        "access",
        "about",
        "open-source-licenses",
    ];
    DEVICE.contains(&canonical(id))
}

/// Pages that show one environment at a time.
pub fn is_single_environment(id: &str) -> bool {
    matches!(id, "providers" | "secrets" | "tools")
}
