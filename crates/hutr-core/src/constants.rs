pub const SESSION_EXTENSION_KEY: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAs6/ceJE7+4XTn9ftUyiJrIgZfmkA8IzgtXsYLqFSu6t2cSQayA6i7fbfo6SlcecVpbXrBoMZocPFVVyt5aCgMmidUO6gFrWyb9dKFNQffZjjdzG0N/4nPnmBA4XeMBa9DBe3X+6y2FtxUBmlglK4tiV8bx8kzcHzY2u4KWcMavD7Jad5F6mGf5mnHoaTEg/4QqGZwBtrZ16BSzC/xSyHmJ3qHn2zNCDikH2jrWEa3Eui1etHlAPAu8snzS5+GnwVmvh0LLY7rrFENDWlgzkkB9jnvrmNxGi5xU9kADJFAesv+G6bj3QgYNlbO8k+7NSHl99TAbQNyd54AlSB1h1IUQIDAQAB";
pub const SESSION_EXTENSION_ID: &str = "cdaajdmmgielmlknbgfafaopffjjinfe";
pub const BUNDLED_CHROMIUM_VERSION: &str = "156.0.8078.79";

pub const UTM_KEYS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_content",
    "utm_term",
    "utm_id",
    "utm_source_platform",
    "utm_creative_format",
    "utm_marketing_tactic",
];

pub const CLICK_IDS: &[&str] = &[
    "dclid",
    "fbclid",
    "gbraid",
    "gclid",
    "msclkid",
    "srsltid",
    "ttclid",
    "wbraid",
    "yclid",
    "_gl",
];

pub const PROTECTED_KEYS: &[&str] = &[
    "x-amz-signature",
    "x-goog-signature",
    "signature",
    "sig",
    "oauth_token",
    "state",
    "code",
];

pub const TRACKERS: &[&str] = &[
    "doubleclick.net",
    "google-analytics.com",
    "hotjar.com",
    "segment.io",
    "amplitude.com",
];

pub const CATEGORIES: &[(&str, &str, &[&str])] = &[
    ("tracker:analytics", "Веб-аналитика", &["mc.yandex.ru", "mc.yandex.com", "stats.wp.com", "static.cloudflareinsights.com"]),
    ("tracker:ads", "Рекламные сети", &["googlesyndication.com", "adservice.google.com", "adnxs.com", "criteo.com", "criteo.net"]),
    ("tracker:replay", "Запись посещений", &["clarity.ms", "fullstory.com", "mouseflow.com", "smartlook.com"]),
    ("tracker:events", "События приложений", &["api.mixpanel.com", "api-js.mixpanel.com", "cdn.segment.com", "api.segment.io"]),
    ("tracker:pixels", "Пиксели соцсетей", &["analytics.tiktok.com", "snap.licdn.com", "analytics.twitter.com", "ct.pinterest.com"]),
    ("url:mail", "Почтовые рассылки", &["mc_cid", "mc_eid", "mkt_tok", "vero_id", "vero_conv"]),
    ("url:google", "Кампании Google", &["gad_source", "gad_campaignid", "gclsrc", "gclaw", "gcldc"]),
    ("url:social", "Переходы из соцсетей", &["igshid", "twclid", "li_fat_id", "epik", "s_cid"]),
    ("url:hubspot", "Кампании HubSpot", &["_hsenc", "_hsmi", "__hstc", "__hssc", "__hsfp"]),
    ("url:matomo", "Кампании Matomo", &["pk_campaign", "pk_kwd", "mtm_campaign", "mtm_source", "mtm_medium", "mtm_keyword"]),
];
