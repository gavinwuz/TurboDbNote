use gpui::{App, Global};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TabGroup {
    pub id: u64,
    pub name: String,
    pub color: usize,
    pub collapsed: bool,
    pub members: Vec<String>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TabGroups {
    pub groups: Vec<TabGroup>,
    pub original: Vec<String>,
    pub next_id: u64,
}
impl Global for TabGroups {}
impl TabGroups {
    pub fn group(&self, key: &str) -> Option<&TabGroup> {
        self.groups
            .iter()
            .find(|g| g.members.iter().any(|k| k == key))
    }
    pub fn assign(&mut self, keys: &[String], id: u64) {
        for g in &mut self.groups {
            g.members.retain(|k| !keys.contains(k));
        }
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == id) {
            for key in keys {
                if !g.members.contains(key) {
                    g.members.push(key.clone());
                }
            }
        }
        self.groups.retain(|g| !g.members.is_empty());
    }
    pub fn create(&mut self, name: String, keys: Vec<String>, order: &[String]) -> u64 {
        if self.groups.is_empty() {
            self.original = order.to_vec();
        }
        self.next_id += 1;
        let id = self.next_id;
        self.groups.push(TabGroup {
            id,
            name,
            color: (id as usize - 1) % 6,
            collapsed: true,
            ..Default::default()
        });
        self.assign(&keys, id);
        id
    }
    pub fn ordered(&self, keys: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for key in keys {
            if let Some(g) = self.group(key) {
                if !out.contains(key) {
                    out.extend(keys.iter().filter(|k| g.members.contains(k)).cloned());
                }
            } else {
                out.push(key.clone());
            }
        }
        out
    }
}
pub fn tab_groups(cx: &App) -> TabGroups {
    cx.try_global::<TabGroups>().cloned().unwrap_or_default()
}
pub const TAB_GROUP_COLORS: [u32; 6] = [0x168c88, 0x3979d3, 0x9256ba, 0xc56c20, 0xc24b75, 0x567c36];

pub struct TabGroupMenus(
    pub fn(crate::menu::PopupMenu, u64, &App) -> crate::menu::PopupMenu,
    pub fn(&str, &App) -> String,
);
impl Global for TabGroupMenus {}
