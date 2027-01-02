use leptos::{ev, prelude::*};

/// Fragment links work on the standalone static host without rewrite rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Map,
    Production,
    Resources,
    Research,
    Mods,
    Saves,
}

impl Page {
    pub const ALL: [Self; 7] = [
        Self::Overview,
        Self::Map,
        Self::Production,
        Self::Resources,
        Self::Research,
        Self::Mods,
        Self::Saves,
    ];

    pub fn href(self) -> &'static str {
        match self {
            Self::Overview => "#overview",
            Self::Map => "#map",
            Self::Production => "#production",
            Self::Resources => "#resources",
            Self::Research => "#research",
            Self::Mods => "#mods",
            Self::Saves => "#saves",
        }
    }

    pub fn server_href(self, id: &str) -> String {
        if self == Self::Overview {
            format!("#server/{id}")
        } else {
            format!("#server/{id}/{}", &self.href()[1..])
        }
    }

    pub fn label(self) -> &'static str {
        crate::i18n::tr(match self {
            Self::Overview => "Overview",
            Self::Map => "Player map",
            Self::Production => "Production",
            Self::Resources => "Resources",
            Self::Research => "Research",
            Self::Mods => "Mods",
            Self::Saves => "Saves & Backups",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub page: Page,
    pub player: Option<String>,
}

impl Route {
    pub fn server(hash: &str) -> Option<&str> {
        hash.strip_prefix("#server/")?.split('/').next()
    }

    pub(super) fn parse(hash: &str) -> Self {
        let tab = match hash.strip_prefix("#server/") {
            Some(path) => path.split_once('/').map_or("", |(_, tab)| tab),
            None => hash.strip_prefix('#').unwrap_or_default(),
        };
        let (base, player) = tab.split_once('/').unwrap_or((tab, ""));
        let page = Page::ALL
            .into_iter()
            .find(|page| &page.href()[1..] == base)
            .unwrap_or(Page::Overview);
        let player = (page == Page::Map && !player.is_empty()).then(|| player.to_owned());
        Self { page, player }
    }

    fn current() -> Self {
        Self::parse(&window().location().hash().unwrap_or_default())
    }

    fn title(&self) {
        document().set_title(&format!(
            "{} · Factorio Server ReFactored · {}",
            self.page.label(),
            if document()
                .document_element()
                .is_some_and(|el| el.has_attribute("data-manager"))
            {
                crate::i18n::tr("Dashboard")
            } else {
                "Sample"
            }
        ));
    }

    pub fn observe() -> ReadSignal<Self> {
        let (route, set_route) = signal(Self::current());
        Effect::new(move |_| route.with(Self::title));
        let listener = window_event_listener(ev::hashchange, move |_| {
            set_route.set(Self::current());
            window().scroll_to_with_x_and_y(0., 0.);
        });
        on_cleanup(move || listener.remove());
        route
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tab_has_a_distinct_round_trip_link() {
        for page in Page::ALL {
            assert_eq!(Route::parse(page.href()), Route { page, player: None });
            let link = page.server_href("beta");
            assert_eq!(Route::server(&link), Some("beta"));
            assert_eq!(Route::parse(&link).page, page);
        }
        assert_eq!(Route::server("#map/Atlas"), None);
        assert_eq!(Route::server("#server/"), Some(""));
    }

    #[test]
    fn only_map_routes_retain_the_player() {
        assert_eq!(Route::parse("#map/Atlas").player.as_deref(), Some("Atlas"));
        assert_eq!(Route::parse("#mods/Atlas").player, None);
        for hash in ["", "#", "#admin", "#map-other"] {
            assert_eq!(Route::parse(hash).page, Page::Overview);
        }
    }
}
