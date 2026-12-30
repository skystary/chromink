//! Native file associations. Windows manages selections in Default Apps.
//! On macOS we query LaunchServices only when opening or applying settings.
pub use chromink_core::codec::FORMATS;

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "macos")]
mod macos {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSString, NSURL};
    use objc2_uniform_type_identifiers::UTType;
    use std::collections::{BTreeMap, HashMap, HashSet};

    use super::FORMATS;

    const BUNDLE_ID: &str = "com.skystary.chromink";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Edit {
        Select(bool),
        Toggle(usize),
        Apply,
        Remove,
    }

    #[derive(Default)]
    pub struct Selection {
        pub checked: HashSet<&'static str>,
        active: usize,
    }

    impl Selection {
        pub fn refresh(&mut self) {
            // Several extensions may resolve to the same type in LaunchServices.
            let mut groups = HashMap::new();
            self.checked.clear();
            for &extension in FORMATS {
                if let Some(uti) = content_type(extension) {
                    if *groups
                        .entry(uti.identifier().to_string())
                        .or_insert_with(|| current_bundle(&uti).as_deref() == Some(BUNDLE_ID))
                    {
                        self.checked.insert(extension);
                    }
                }
            }
            self.active = self.checked.len();
        }

        pub fn status(&self) -> String {
            format!("当前有 {} 个格式默认使用 Chromink 打开", self.active)
        }

        pub fn edit(&mut self, edit: Edit) -> Result<Option<&'static str>, String> {
            match edit {
                Edit::Select(true) => self.checked.extend(FORMATS),
                Edit::Select(false) => self.checked.clear(),
                Edit::Toggle(index) => {
                    if let Some(&extension) = FORMATS.get(index) {
                        if !self.checked.remove(extension) {
                            self.checked.insert(extension);
                        }
                    }
                }
                Edit::Apply | Edit::Remove => {
                    let remove = edit == Edit::Remove;
                    set(&self.checked, remove)?;
                    self.refresh();
                    return Ok(Some(if remove {
                        "已请求移除关联"
                    } else {
                        "已提交文件关联设置"
                    }));
                }
            }
            Ok(None)
        }
    }

    fn our_app_url() -> Option<objc2::rc::Retained<NSURL>> {
        NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(BUNDLE_ID))
    }

    fn bundle_identifier(url: &NSURL) -> Option<String> {
        NSBundle::bundleWithURL(url)
            .and_then(|bundle| bundle.bundleIdentifier())
            .map(|identifier| identifier.to_string())
    }

    fn content_type(extension: &str) -> Option<objc2::rc::Retained<UTType>> {
        UTType::typeWithFilenameExtension(&NSString::from_str(extension))
    }

    fn current_app(uti: &UTType) -> Option<objc2::rc::Retained<NSURL>> {
        NSWorkspace::sharedWorkspace().URLForApplicationToOpenContentType(uti)
    }

    fn current_bundle(uti: &UTType) -> Option<String> {
        current_app(uti).and_then(|url| bundle_identifier(&url))
    }

    fn set_default(app: &NSURL, uti: &UTType) {
        NSWorkspace::sharedWorkspace()
            .setDefaultApplicationAtURL_toOpenContentType_completionHandler(app, uti, None);
    }

    fn fallback_app(uti: &UTType) -> Option<objc2::rc::Retained<NSURL>> {
        let workspace = NSWorkspace::sharedWorkspace();
        let candidates = workspace.URLsForApplicationsToOpenContentType(uti);
        for candidate in &candidates {
            if bundle_identifier(&candidate).as_deref() != Some(BUNDLE_ID) {
                return Some(candidate.clone());
            }
        }
        None
    }

    fn set(checked: &HashSet<&str>, remove: bool) -> Result<(), String> {
        let ours = our_app_url().ok_or("请从应用包启动 Chromink 后再设置文件关联")?;
        let mut groups = BTreeMap::new();
        for &extension in FORMATS {
            if let Some(uti) = content_type(extension) {
                let selected = !remove && checked.contains(extension);
                let id = uti.identifier().to_string();
                groups.entry(id).or_insert((uti, false)).1 |= selected;
            }
        }
        for (uti, selected) in groups.into_values() {
            let is_ours = current_bundle(&uti).as_deref() == Some(BUNDLE_ID);
            if selected && !is_ours {
                set_default(&ours, &uti);
            } else if !selected && is_ours {
                if let Some(app) = fallback_app(&uti) {
                    set_default(&app, &uti);
                }
            }
        }
        Ok(())
    }

    pub fn open_default_apps() -> Result<(), String> {
        if crate::system::open_url("x-apple.systempreferences:com.apple.Desktop-Settings.extension")
        {
            Ok(())
        } else {
            Err("无法打开系统默认应用设置".into())
        }
    }
}

#[cfg(windows)]
pub fn open_default_apps() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:defaultapps")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn local_selection_does_not_change_the_registered_status() {
        let mut selection = Selection::default();
        let initial = selection.status();
        for edit in [Edit::Toggle(0), Edit::Toggle(usize::MAX)] {
            assert_eq!(selection.edit(edit), Ok(None));
        }
        assert_eq!(selection.checked.len(), 1);
        assert!(selection.checked.contains(FORMATS[0]));
        selection.edit(Edit::Toggle(0)).unwrap();
        assert!(selection.checked.is_empty());
        selection.edit(Edit::Select(true)).unwrap();
        assert_eq!(selection.checked.len(), FORMATS.len());
        selection.edit(Edit::Select(false)).unwrap();
        assert!(selection.checked.is_empty());
        assert_eq!(selection.status(), initial);
    }
}
