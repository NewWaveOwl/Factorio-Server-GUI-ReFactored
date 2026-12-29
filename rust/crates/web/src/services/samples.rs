//! Read-only design examples. Missing telemetry stays unavailable.
use crate::models::{Details, InstalledMod, Rate, Research, Save};

pub const ORBIT: Details = Details {
    has_resource_history: true,
    surface: Some("Nauvis"),
    production: &[
        Rate {
            pack: "Automation",
            produced: 76.4,
            consumed: 65.2,
        },
        Rate {
            pack: "Logistic",
            produced: 72.6,
            consumed: 65.2,
        },
        Rate {
            pack: "Chemical",
            produced: 65.2,
            consumed: 64.1,
        },
        Rate {
            pack: "Production",
            produced: 57.1,
            consumed: 54.8,
        },
        Rate {
            pack: "Utility",
            produced: 49.8,
            consumed: 48.5,
        },
        Rate {
            pack: "Military",
            produced: 44.4,
            consumed: 42.7,
        },
    ],
    research: Some(Research {
        name: "Worker robot speed 4",
        completed: 170,
        required: 250,
        queue: &[
            "Worker robot cargo size 2",
            "Worker robot speed 5",
            "Worker robot cargo size 3",
        ],
    }),
    featured_mods: &[
        InstalledMod {
            name: "Space Exploration",
            version: "0.6.145",
            category: "Overhaul",
            image: "Nauvis",
        },
        InstalledMod {
            name: "Krastorio 2",
            version: "1.3.30",
            category: "Overhaul",
            image: "Lab",
        },
        InstalledMod {
            name: "AAI Industry",
            version: "0.5.22",
            category: "Production",
            image: "IronPlate",
        },
        InstalledMod {
            name: "Bottleneck Lite",
            version: "1.2.8",
            category: "Utilities",
            image: "LogisticSciencePack",
        },
        InstalledMod {
            name: "Even Distribution",
            version: "1.0.10",
            category: "Logistics",
            image: "WorkerRobotsStorage",
        },
        InstalledMod {
            name: "Factory Planner",
            version: "1.1.80",
            category: "Utilities",
            image: "WorkerRobotsSpeed",
        },
    ],
    saves: &[
        Save {
            name: "_autosave3",
            age: "7 min ago",
            size_mib: 182,
        },
        Save {
            name: "_autosave2",
            age: "12 min ago",
            size_mib: 181,
        },
        Save {
            name: "_autosave1",
            age: "17 min ago",
            size_mib: 181,
        },
        Save {
            name: "Rail expansion",
            age: "3 hours ago",
            size_mib: 179,
        },
        Save {
            name: "First rocket",
            age: "Yesterday",
            size_mib: 172,
        },
        Save {
            name: "Main bus",
            age: "3 days ago",
            size_mib: 160,
        },
    ],
    backups: &[
        "Hourly · 42 min ago",
        "Hourly · 1h 42m ago",
        "Daily · Yesterday",
        "Daily · 2 days ago",
    ],
};

pub const VALLEY: Details = Details {
    has_resource_history: false,
    surface: None,
    production: &[],
    research: None,
    featured_mods: &[],
    saves: &[Save {
        name: "_autosave1",
        age: "11 min ago",
        size_mib: 45,
    }],
    backups: &[],
};
