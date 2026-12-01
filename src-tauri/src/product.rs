//! Values that make a build sellable. They are public, set at build time, and absent from
//! source builds, which are then unlocked and never check for updates. See docs/SELLING.md.

pub struct Product {
    pub org: Option<String>,
    pub benefit: Option<String>,
    pub api: String,
    pub buy_url: Option<String>,
    pub portal_url: Option<String>,
    pub update_url: Option<String>,
    pub update_key: Option<String>,
}

fn pick(_name: &str, built: Option<&'static str>) -> Option<String> {
    // Only a debug test run may point these somewhere else.
    #[cfg(debug_assertions)]
    if std::env::var_os("NEXUS_E2E_SCRIPT").is_some() {
        return std::env::var(_name).ok().filter(|v| !v.is_empty());
    }
    built.map(str::to_owned).filter(|v| !v.trim().is_empty())
}

pub fn product() -> Product {
    Product {
        org: pick("NEXUS_POLAR_ORG", option_env!("NEXUS_POLAR_ORG")),
        benefit: pick("NEXUS_POLAR_BENEFIT", option_env!("NEXUS_POLAR_BENEFIT")),
        api: pick("NEXUS_POLAR_API", option_env!("NEXUS_POLAR_API")).unwrap_or_else(|| "https://api.polar.sh".into()),
        buy_url: pick("NEXUS_BUY_URL", option_env!("NEXUS_BUY_URL")),
        portal_url: pick("NEXUS_PORTAL_URL", option_env!("NEXUS_PORTAL_URL")),
        update_url: pick("NEXUS_UPDATE_URL", option_env!("NEXUS_UPDATE_URL")),
        update_key: pick("NEXUS_UPDATE_PUBKEY", option_env!("NEXUS_UPDATE_PUBKEY")),
    }
}
