use std::collections::HashSet;

use glintshot_core::system::AppRef;

pub const MAX_APPS: usize = 200;

pub struct Candidate {
    pub pid: i32,
    pub regular: bool,
    pub id: Option<String>,
    pub name: Option<String>,
}

fn last_part(id: &str) -> &str {
    id.rsplit('.').find(|part| !part.is_empty()).unwrap_or(id)
}

pub fn app_ref(id: Option<String>, name: Option<String>) -> Option<AppRef> {
    let id = id.filter(|id| !id.is_empty())?;
    let name = name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| last_part(&id).to_owned());
    Some(AppRef { id, name })
}

pub fn pickable(candidates: impl IntoIterator<Item = Candidate>, own_pid: i32) -> Vec<AppRef> {
    let mut seen = HashSet::new();
    let mut apps: Vec<AppRef> = candidates
        .into_iter()
        .filter(|app| app.regular && app.pid != own_pid)
        .filter_map(|app| app_ref(app.id, app.name))
        .filter(|app| seen.insert(app.id.clone()))
        .collect();
    apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
    apps.truncate(MAX_APPS);
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: i32 = 1;

    fn app(pid: i32, id: &str, name: &str) -> Candidate {
        Candidate {
            pid,
            regular: true,
            id: Some(id.to_owned()),
            name: Some(name.to_owned()),
        }
    }

    fn names(candidates: Vec<Candidate>) -> Vec<String> {
        pickable(candidates, OWN)
            .into_iter()
            .map(|app| app.name)
            .collect()
    }

    #[test]
    fn only_other_regular_apps_with_an_id_are_listed_by_name() {
        let listed = names(vec![
            app(2, "org.zed", "zed"),
            app(OWN, "app.glintshot", "Glintshot"),
            Candidate {
                regular: false,
                ..app(3, "org.agent", "Agent")
            },
            Candidate {
                id: None,
                ..app(4, "", "No id")
            },
            app(5, "", "Empty id"),
            app(6, "org.Alpha", "Alpha"),
            app(7, "org.mail", "Mail"),
            app(8, "org.beta", "beta"),
        ]);
        assert_eq!(listed, ["Alpha", "beta", "Mail", "zed"]);
    }

    #[test]
    fn an_app_that_runs_twice_is_listed_once() {
        let listed = names(vec![
            app(2, "org.mail", "Mail"),
            app(3, "org.alpha", "Mail"),
            app(4, "org.mail", "Mail"),
        ]);
        assert_eq!(listed, ["Mail", "Mail"]);
    }

    #[test]
    fn a_missing_name_is_the_last_part_of_the_id() {
        for name in [None, Some(String::new()), Some(" ".to_owned())] {
            let found = app_ref(Some("com.example.notes".to_owned()), name).unwrap();
            assert_eq!(
                (found.id.as_str(), found.name.as_str()),
                ("com.example.notes", "notes")
            );
        }
    }

    #[test]
    fn the_list_stops_at_two_hundred_apps() {
        let many = |count: i32| {
            (0..count)
                .rev()
                .map(|n| app(n + 2, &format!("org.app{n:03}"), &format!("App {n:03}")))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(many(200)).len(), 200);
        let listed = names(many(201));
        assert_eq!(listed.len(), 200);
        assert_eq!(listed.last().map(String::as_str), Some("App 199"));
    }
}
