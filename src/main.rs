use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::num::NonZeroUsize;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Extension, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use hashavatar::{
    AccessoryStack, AvatarAccessory, AvatarBackground, AvatarExpression, AvatarIdentity,
    AvatarKind, AvatarPalette as AvatarColor, AvatarRequest as HashavatarRequest, AvatarShape,
    AvatarStyle, PreparedAvatar, StyleResolutionPolicy,
    formats::{AvatarOutputFormat, EncodedAvatar, encode},
};
use image::{GenericImage, ImageBuffer, Rgba, RgbaImage};
use ipnet::IpNet;
use lru::LruCache;
use opentelemetry::metrics::{Counter, Histogram};
use opentelemetry::{KeyValue, global};
use opentelemetry_otlp::{Protocol, WithExportConfig};
use opentelemetry_sdk::metrics::SdkMeterProvider;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, Semaphore};

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8080;
const TRUSTED_PROXIES_ENV: &str = "HASHAVATAR_TRUSTED_PROXIES";
const DEFAULT_ID: &str = "cat@hashavatar.app";
const SITE_NAME: &str = "hashavatar.app";
const SITE_URL: &str = "https://hashavatar.app";
const REPOSITORY_URL: &str = "https://github.com/valkyoth/hashavatar-website";
const CRATE_URL: &str = "https://crates.io/crates/hashavatar/";
const DEFAULT_NAMESPACE_TENANT: &str = "public";
// This is an identity input, not a release label. Preserve it for existing URLs.
const DEFAULT_NAMESPACE_STYLE: &str = "v2-alpha5";
const DEFAULT_HASH_ALGORITHM: &str = "sha512";
const DEFAULT_SIZE: u32 = 256;
const DEFAULT_ACCESSORY: Option<AvatarAccessory> = None;
const DEFAULT_COLOR: AvatarColor = AvatarColor::Default;
const DEFAULT_EXPRESSION: AvatarExpression = AvatarExpression::Default;
const DEFAULT_SHAPE: AvatarShape = AvatarShape::Square;
const AVATAR_TIMEOUT_MS: u64 = 3_000;
const OG_TIMEOUT_MS: u64 = AVATAR_TIMEOUT_MS * 3;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
const MAX_RATE_LIMIT_BUCKETS: usize = 65_536;
const RATE_LIMIT_SHARDS: usize = 64;
const RENDER_BUDGET: usize = 16;
const OG_RENDER_UNITS: u32 = 4;
const INTERNAL_ERROR_MESSAGE: &str = "An internal server error occurred.";
const MIN_SIZE: u32 = 64;
const MAX_SIZE: u32 = 1024;
const MAX_ID_BYTES: usize = 512;
const MAX_NAMESPACE_COMPONENT_BYTES: usize = 64;
const MAX_REQUEST_BODY_BYTES: usize = 4 * 1024;
const AVATAR_ENDPOINT: &str = "/v1/avatar.webp";
const PRESET_PAGE_SIZE: usize = 12;
const INVALID_NAMESPACE_MESSAGE: &str = "invalid namespace: tenant and style_version must be 1-64 ASCII letters, digits, hyphens, or underscores";
const INVALID_HASH_ALGORITHM_MESSAGE: &str = "unsupported hash algorithm: expected sha512";
const INVALID_AVATAR_FORMAT_MESSAGE: &str = "unsupported avatar format: expected webp";
const INVALID_AVATAR_KIND_MESSAGE: &str = "unsupported avatar kind";
const INVALID_AVATAR_BACKGROUND_MESSAGE: &str = "unsupported avatar background";
const INVALID_AVATAR_ACCESSORY_MESSAGE: &str = "unsupported avatar accessory";
const INVALID_AVATAR_COLOR_MESSAGE: &str = "unsupported avatar color";
const INVALID_AVATAR_EXPRESSION_MESSAGE: &str = "unsupported avatar expression";
const INVALID_AVATAR_SHAPE_MESSAGE: &str = "unsupported avatar shape";
const INVALID_AVATAR_RENDER_MESSAGE: &str = "avatar generation failed";
const OTEL_SERVICE_NAME: &str = "hashavatar-website";
const COUNTRY_UNKNOWN: &str = "unknown";
const MAX_VISIBLE_SECONDS: u64 = 86_400;
const DEFAULT_LOCALE_ID: &str = "en-EU";
const LOCALES_TOML: &str = include_str!("../config/locales.toml");
const EN_EU_KEYS_TOML: &str = include_str!("../config/i18n/keys/en-EU.toml");
const EN_GB_KEYS_TOML: &str = include_str!("../config/i18n/keys/en-GB.toml");
const EN_US_KEYS_TOML: &str = include_str!("../config/i18n/keys/en-US.toml");
const FR_FR_KEYS_TOML: &str = include_str!("../config/i18n/keys/fr-FR.toml");
const DE_DE_KEYS_TOML: &str = include_str!("../config/i18n/keys/de-DE.toml");
const SV_SE_KEYS_TOML: &str = include_str!("../config/i18n/keys/sv-SE.toml");
const NB_NO_KEYS_TOML: &str = include_str!("../config/i18n/keys/nb-NO.toml");
const NL_NL_KEYS_TOML: &str = include_str!("../config/i18n/keys/nl-NL.toml");
const FI_FI_KEYS_TOML: &str = include_str!("../config/i18n/keys/fi-FI.toml");
const IS_IS_KEYS_TOML: &str = include_str!("../config/i18n/keys/is-IS.toml");
const ES_ES_KEYS_TOML: &str = include_str!("../config/i18n/keys/es-ES.toml");
const PT_PT_KEYS_TOML: &str = include_str!("../config/i18n/keys/pt-PT.toml");
const IT_IT_KEYS_TOML: &str = include_str!("../config/i18n/keys/it-IT.toml");
const JA_JP_KEYS_TOML: &str = include_str!("../config/i18n/keys/ja-JP.toml");
const ZH_CN_KEYS_TOML: &str = include_str!("../config/i18n/keys/zh-CN.toml");
const ZH_TW_KEYS_TOML: &str = include_str!("../config/i18n/keys/zh-TW.toml");
const VI_VN_KEYS_TOML: &str = include_str!("../config/i18n/keys/vi-VN.toml");
const TH_TH_KEYS_TOML: &str = include_str!("../config/i18n/keys/th-TH.toml");
const HI_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/hi-IN.toml");
const BN_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/bn-IN.toml");
const TA_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/ta-IN.toml");
const EO_001_KEYS_TOML: &str = include_str!("../config/i18n/keys/eo-001.toml");
const DA_DK_KEYS_TOML: &str = include_str!("../config/i18n/keys/da-DK.toml");
const LA_VA_KEYS_TOML: &str = include_str!("../config/i18n/keys/la-VA.toml");
const GSW_CH_KEYS_TOML: &str = include_str!("../config/i18n/keys/gsw-CH.toml");
const KO_KR_KEYS_TOML: &str = include_str!("../config/i18n/keys/ko-KR.toml");
const RU_RU_KEYS_TOML: &str = include_str!("../config/i18n/keys/ru-RU.toml");
const UK_UA_KEYS_TOML: &str = include_str!("../config/i18n/keys/uk-UA.toml");
const TR_TR_KEYS_TOML: &str = include_str!("../config/i18n/keys/tr-TR.toml");
const LT_LT_KEYS_TOML: &str = include_str!("../config/i18n/keys/lt-LT.toml");
const LV_LV_KEYS_TOML: &str = include_str!("../config/i18n/keys/lv-LV.toml");
const PL_PL_KEYS_TOML: &str = include_str!("../config/i18n/keys/pl-PL.toml");
const EL_GR_KEYS_TOML: &str = include_str!("../config/i18n/keys/el-GR.toml");
const HU_HU_KEYS_TOML: &str = include_str!("../config/i18n/keys/hu-HU.toml");
const ET_EE_KEYS_TOML: &str = include_str!("../config/i18n/keys/et-EE.toml");
const OVD_SE_KEYS_TOML: &str = include_str!("../config/i18n/keys/ovd-SE.toml");
const BG_BG_KEYS_TOML: &str = include_str!("../config/i18n/keys/bg-BG.toml");
const CS_CZ_KEYS_TOML: &str = include_str!("../config/i18n/keys/cs-CZ.toml");
const HR_HR_KEYS_TOML: &str = include_str!("../config/i18n/keys/hr-HR.toml");
const BE_BY_KEYS_TOML: &str = include_str!("../config/i18n/keys/be-BY.toml");
const GA_IE_KEYS_TOML: &str = include_str!("../config/i18n/keys/ga-IE.toml");
const LB_LU_KEYS_TOML: &str = include_str!("../config/i18n/keys/lb-LU.toml");
const RO_RO_KEYS_TOML: &str = include_str!("../config/i18n/keys/ro-RO.toml");
const SR_RS_KEYS_TOML: &str = include_str!("../config/i18n/keys/sr-RS.toml");
const NAP_IT_KEYS_TOML: &str = include_str!("../config/i18n/keys/nap-IT.toml");
const SK_SK_KEYS_TOML: &str = include_str!("../config/i18n/keys/sk-SK.toml");
const SL_SI_KEYS_TOML: &str = include_str!("../config/i18n/keys/sl-SI.toml");
const FY_NL_KEYS_TOML: &str = include_str!("../config/i18n/keys/fy-NL.toml");
const SE_NO_KEYS_TOML: &str = include_str!("../config/i18n/keys/se-NO.toml");
const SCN_IT_KEYS_TOML: &str = include_str!("../config/i18n/keys/scn-IT.toml");
const AR_001_KEYS_TOML: &str = include_str!("../config/i18n/keys/ar-001.toml");
const ID_ID_KEYS_TOML: &str = include_str!("../config/i18n/keys/id-ID.toml");
const UR_PK_KEYS_TOML: &str = include_str!("../config/i18n/keys/ur-PK.toml");
const MR_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/mr-IN.toml");
const JV_ID_KEYS_TOML: &str = include_str!("../config/i18n/keys/jv-ID.toml");
const MS_MY_KEYS_TOML: &str = include_str!("../config/i18n/keys/ms-MY.toml");
const FIL_PH_KEYS_TOML: &str = include_str!("../config/i18n/keys/fil-PH.toml");
const FA_IR_KEYS_TOML: &str = include_str!("../config/i18n/keys/fa-IR.toml");
const HE_IL_KEYS_TOML: &str = include_str!("../config/i18n/keys/he-IL.toml");
const SW_KE_KEYS_TOML: &str = include_str!("../config/i18n/keys/sw-KE.toml");
const PA_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/pa-IN.toml");
const TE_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/te-IN.toml");
const GU_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/gu-IN.toml");
const KN_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/kn-IN.toml");
const ML_IN_KEYS_TOML: &str = include_str!("../config/i18n/keys/ml-IN.toml");
const NE_NP_KEYS_TOML: &str = include_str!("../config/i18n/keys/ne-NP.toml");
const SI_LK_KEYS_TOML: &str = include_str!("../config/i18n/keys/si-LK.toml");
const MY_MM_KEYS_TOML: &str = include_str!("../config/i18n/keys/my-MM.toml");
const KM_KH_KEYS_TOML: &str = include_str!("../config/i18n/keys/km-KH.toml");
const LO_LA_KEYS_TOML: &str = include_str!("../config/i18n/keys/lo-LA.toml");
const MN_MN_KEYS_TOML: &str = include_str!("../config/i18n/keys/mn-MN.toml");
const HA_NG_KEYS_TOML: &str = include_str!("../config/i18n/keys/ha-NG.toml");
const YO_NG_KEYS_TOML: &str = include_str!("../config/i18n/keys/yo-NG.toml");
const IG_NG_KEYS_TOML: &str = include_str!("../config/i18n/keys/ig-NG.toml");
const AM_ET_KEYS_TOML: &str = include_str!("../config/i18n/keys/am-ET.toml");
const OM_ET_KEYS_TOML: &str = include_str!("../config/i18n/keys/om-ET.toml");
const SO_SO_KEYS_TOML: &str = include_str!("../config/i18n/keys/so-SO.toml");
const ZU_ZA_KEYS_TOML: &str = include_str!("../config/i18n/keys/zu-ZA.toml");
const AF_ZA_KEYS_TOML: &str = include_str!("../config/i18n/keys/af-ZA.toml");
const CA_ES_KEYS_TOML: &str = include_str!("../config/i18n/keys/ca-ES.toml");
const EU_ES_KEYS_TOML: &str = include_str!("../config/i18n/keys/eu-ES.toml");
const GL_ES_KEYS_TOML: &str = include_str!("../config/i18n/keys/gl-ES.toml");
const CY_GB_KEYS_TOML: &str = include_str!("../config/i18n/keys/cy-GB.toml");
const SQ_AL_KEYS_TOML: &str = include_str!("../config/i18n/keys/sq-AL.toml");
const BS_BA_KEYS_TOML: &str = include_str!("../config/i18n/keys/bs-BA.toml");
const MK_MK_KEYS_TOML: &str = include_str!("../config/i18n/keys/mk-MK.toml");
const MT_MT_KEYS_TOML: &str = include_str!("../config/i18n/keys/mt-MT.toml");
const HY_AM_KEYS_TOML: &str = include_str!("../config/i18n/keys/hy-AM.toml");
const KA_GE_KEYS_TOML: &str = include_str!("../config/i18n/keys/ka-GE.toml");
const AZ_AZ_KEYS_TOML: &str = include_str!("../config/i18n/keys/az-AZ.toml");
const KK_KZ_KEYS_TOML: &str = include_str!("../config/i18n/keys/kk-KZ.toml");
const UZ_UZ_KEYS_TOML: &str = include_str!("../config/i18n/keys/uz-UZ.toml");
const KY_KG_KEYS_TOML: &str = include_str!("../config/i18n/keys/ky-KG.toml");
const TG_TJ_KEYS_TOML: &str = include_str!("../config/i18n/keys/tg-TJ.toml");
const TK_TM_KEYS_TOML: &str = include_str!("../config/i18n/keys/tk-TM.toml");
const PS_AF_KEYS_TOML: &str = include_str!("../config/i18n/keys/ps-AF.toml");
const CKB_IQ_KEYS_TOML: &str = include_str!("../config/i18n/keys/ckb-IQ.toml");
const KU_TR_KEYS_TOML: &str = include_str!("../config/i18n/keys/ku-TR.toml");
const TI_ER_KEYS_TOML: &str = include_str!("../config/i18n/keys/ti-ER.toml");
const RW_RW_KEYS_TOML: &str = include_str!("../config/i18n/keys/rw-RW.toml");
const MG_MG_KEYS_TOML: &str = include_str!("../config/i18n/keys/mg-MG.toml");
const SN_ZW_KEYS_TOML: &str = include_str!("../config/i18n/keys/sn-ZW.toml");
const XH_ZA_KEYS_TOML: &str = include_str!("../config/i18n/keys/xh-ZA.toml");

#[derive(Debug, Clone, Deserialize)]
struct LocaleConfig {
    default_locale: String,
    locales: Vec<Locale>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
struct Locale {
    locale_id: String,
    html_lang: String,
    dir: Option<String>,
    url_prefix: String,
    display_name: String,
    flag: String,
}

#[derive(Clone, Copy)]
struct I18n {
    locale: &'static Locale,
    keys: &'static toml::Value,
}

static LOCALE_CONFIG: LazyLock<LocaleConfig> = LazyLock::new(|| {
    let config = toml::from_str::<LocaleConfig>(LOCALES_TOML)
        .unwrap_or_else(|error| panic!("valid locale config TOML: {error}"));
    validate_locale_config(&config).unwrap_or_else(|error| panic!("valid locale config: {error}"));
    config
});

static EN_EU_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("en-EU", EN_EU_KEYS_TOML));
static EN_GB_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("en-GB", EN_GB_KEYS_TOML));
static EN_US_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("en-US", EN_US_KEYS_TOML));
static FR_FR_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("fr-FR", FR_FR_KEYS_TOML));
static DE_DE_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("de-DE", DE_DE_KEYS_TOML));
static SV_SE_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("sv-SE", SV_SE_KEYS_TOML));
static NB_NO_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("nb-NO", NB_NO_KEYS_TOML));
static NL_NL_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("nl-NL", NL_NL_KEYS_TOML));
static FI_FI_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("fi-FI", FI_FI_KEYS_TOML));
static IS_IS_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("is-IS", IS_IS_KEYS_TOML));
static ES_ES_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("es-ES", ES_ES_KEYS_TOML));
static PT_PT_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("pt-PT", PT_PT_KEYS_TOML));
static IT_IT_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("it-IT", IT_IT_KEYS_TOML));
static JA_JP_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ja-JP", JA_JP_KEYS_TOML));
static ZH_CN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("zh-CN", ZH_CN_KEYS_TOML));
static ZH_TW_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("zh-TW", ZH_TW_KEYS_TOML));
static VI_VN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("vi-VN", VI_VN_KEYS_TOML));
static TH_TH_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("th-TH", TH_TH_KEYS_TOML));
static HI_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("hi-IN", HI_IN_KEYS_TOML));
static BN_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("bn-IN", BN_IN_KEYS_TOML));
static TA_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ta-IN", TA_IN_KEYS_TOML));
static EO_001_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("eo-001", EO_001_KEYS_TOML));
static DA_DK_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("da-DK", DA_DK_KEYS_TOML));
static LA_VA_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("la-VA", LA_VA_KEYS_TOML));
static GSW_CH_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("gsw-CH", GSW_CH_KEYS_TOML));
static KO_KR_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ko-KR", KO_KR_KEYS_TOML));
static RU_RU_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ru-RU", RU_RU_KEYS_TOML));
static UK_UA_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("uk-UA", UK_UA_KEYS_TOML));
static TR_TR_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("tr-TR", TR_TR_KEYS_TOML));
static LT_LT_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("lt-LT", LT_LT_KEYS_TOML));
static LV_LV_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("lv-LV", LV_LV_KEYS_TOML));
static PL_PL_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("pl-PL", PL_PL_KEYS_TOML));
static EL_GR_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("el-GR", EL_GR_KEYS_TOML));
static HU_HU_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("hu-HU", HU_HU_KEYS_TOML));
static ET_EE_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("et-EE", ET_EE_KEYS_TOML));
static OVD_SE_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ovd-SE", OVD_SE_KEYS_TOML));
static BG_BG_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("bg-BG", BG_BG_KEYS_TOML));
static CS_CZ_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("cs-CZ", CS_CZ_KEYS_TOML));
static HR_HR_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("hr-HR", HR_HR_KEYS_TOML));
static BE_BY_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("be-BY", BE_BY_KEYS_TOML));
static GA_IE_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ga-IE", GA_IE_KEYS_TOML));
static LB_LU_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("lb-LU", LB_LU_KEYS_TOML));
static RO_RO_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ro-RO", RO_RO_KEYS_TOML));
static SR_RS_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("sr-RS", SR_RS_KEYS_TOML));
static NAP_IT_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("nap-IT", NAP_IT_KEYS_TOML));
static SK_SK_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("sk-SK", SK_SK_KEYS_TOML));
static SL_SI_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("sl-SI", SL_SI_KEYS_TOML));
static FY_NL_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("fy-NL", FY_NL_KEYS_TOML));
static SE_NO_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("se-NO", SE_NO_KEYS_TOML));
static SCN_IT_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("scn-IT", SCN_IT_KEYS_TOML));
static AR_001_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ar-001", AR_001_KEYS_TOML));
static ID_ID_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("id-ID", ID_ID_KEYS_TOML));
static UR_PK_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ur-PK", UR_PK_KEYS_TOML));
static MR_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("mr-IN", MR_IN_KEYS_TOML));
static JV_ID_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("jv-ID", JV_ID_KEYS_TOML));
static MS_MY_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ms-MY", MS_MY_KEYS_TOML));
static FIL_PH_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("fil-PH", FIL_PH_KEYS_TOML));
static FA_IR_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("fa-IR", FA_IR_KEYS_TOML));
static HE_IL_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("he-IL", HE_IL_KEYS_TOML));
static SW_KE_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("sw-KE", SW_KE_KEYS_TOML));
static PA_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("pa-IN", PA_IN_KEYS_TOML));
static TE_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("te-IN", TE_IN_KEYS_TOML));
static GU_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("gu-IN", GU_IN_KEYS_TOML));
static KN_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("kn-IN", KN_IN_KEYS_TOML));
static ML_IN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ml-IN", ML_IN_KEYS_TOML));
static NE_NP_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ne-NP", NE_NP_KEYS_TOML));
static SI_LK_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("si-LK", SI_LK_KEYS_TOML));
static MY_MM_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("my-MM", MY_MM_KEYS_TOML));
static KM_KH_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("km-KH", KM_KH_KEYS_TOML));
static LO_LA_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("lo-LA", LO_LA_KEYS_TOML));
static MN_MN_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("mn-MN", MN_MN_KEYS_TOML));
static HA_NG_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ha-NG", HA_NG_KEYS_TOML));
static YO_NG_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("yo-NG", YO_NG_KEYS_TOML));
static IG_NG_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ig-NG", IG_NG_KEYS_TOML));
static AM_ET_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("am-ET", AM_ET_KEYS_TOML));
static OM_ET_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("om-ET", OM_ET_KEYS_TOML));
static SO_SO_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("so-SO", SO_SO_KEYS_TOML));
static ZU_ZA_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("zu-ZA", ZU_ZA_KEYS_TOML));
static AF_ZA_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("af-ZA", AF_ZA_KEYS_TOML));
static CA_ES_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ca-ES", CA_ES_KEYS_TOML));
static EU_ES_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("eu-ES", EU_ES_KEYS_TOML));
static GL_ES_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("gl-ES", GL_ES_KEYS_TOML));
static CY_GB_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("cy-GB", CY_GB_KEYS_TOML));
static SQ_AL_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("sq-AL", SQ_AL_KEYS_TOML));
static BS_BA_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("bs-BA", BS_BA_KEYS_TOML));
static MK_MK_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("mk-MK", MK_MK_KEYS_TOML));
static MT_MT_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("mt-MT", MT_MT_KEYS_TOML));
static HY_AM_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("hy-AM", HY_AM_KEYS_TOML));
static KA_GE_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ka-GE", KA_GE_KEYS_TOML));
static AZ_AZ_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("az-AZ", AZ_AZ_KEYS_TOML));
static KK_KZ_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("kk-KZ", KK_KZ_KEYS_TOML));
static UZ_UZ_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("uz-UZ", UZ_UZ_KEYS_TOML));
static KY_KG_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ky-KG", KY_KG_KEYS_TOML));
static TG_TJ_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("tg-TJ", TG_TJ_KEYS_TOML));
static TK_TM_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("tk-TM", TK_TM_KEYS_TOML));
static PS_AF_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ps-AF", PS_AF_KEYS_TOML));
static CKB_IQ_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ckb-IQ", CKB_IQ_KEYS_TOML));
static KU_TR_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ku-TR", KU_TR_KEYS_TOML));
static TI_ER_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("ti-ER", TI_ER_KEYS_TOML));
static RW_RW_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("rw-RW", RW_RW_KEYS_TOML));
static MG_MG_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("mg-MG", MG_MG_KEYS_TOML));
static SN_ZW_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("sn-ZW", SN_ZW_KEYS_TOML));
static XH_ZA_KEYS: LazyLock<toml::Value> =
    LazyLock::new(|| parse_locale_keys("xh-ZA", XH_ZA_KEYS_TOML));

fn validate_locale_config(config: &LocaleConfig) -> Result<(), String> {
    if config.default_locale != DEFAULT_LOCALE_ID {
        return Err(format!("default locale must be {DEFAULT_LOCALE_ID}"));
    }
    if config.locales.is_empty() {
        return Err("at least one locale is required".to_string());
    }

    let mut locale_ids = std::collections::BTreeSet::new();
    let mut prefixes = std::collections::BTreeSet::new();
    for locale in &config.locales {
        if locale.locale_id.trim().is_empty()
            || locale.html_lang.trim().is_empty()
            || locale.url_prefix.trim().is_empty()
            || locale.display_name.trim().is_empty()
            || locale.flag.trim().is_empty()
        {
            return Err("locale fields must not be empty".to_string());
        }
        if !locale_ids.insert(locale.locale_id.as_str()) {
            return Err(format!("duplicate locale id {}", locale.locale_id));
        }
        if !prefixes.insert(locale.url_prefix.as_str()) {
            return Err(format!("duplicate locale prefix {}", locale.url_prefix));
        }
        if locale.url_prefix != locale.url_prefix.to_ascii_lowercase()
            || locale.url_prefix.contains('/')
            || locale.url_prefix.contains(char::is_whitespace)
        {
            return Err(format!("invalid locale prefix {}", locale.url_prefix));
        }
        if let Some(dir) = locale.dir.as_deref()
            && dir != "ltr"
            && dir != "rtl"
        {
            return Err(format!("invalid locale direction {dir}"));
        }
    }
    if !locale_ids.contains(config.default_locale.as_str()) {
        return Err("default locale missing from locale list".to_string());
    }
    Ok(())
}

fn parse_locale_keys(expected_locale_id: &str, raw: &str) -> toml::Value {
    let keys = toml::from_str::<toml::Value>(raw)
        .unwrap_or_else(|error| panic!("valid i18n key TOML for {expected_locale_id}: {error}"));
    let locale_id = keys
        .get("locale_id")
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    assert_eq!(
        locale_id, expected_locale_id,
        "i18n key locale_id must match filename"
    );
    keys
}

fn locales() -> &'static [Locale] {
    &LOCALE_CONFIG.locales
}

fn default_locale() -> &'static Locale {
    locale_by_id(DEFAULT_LOCALE_ID).expect("validated default locale exists")
}

fn locale_by_id(locale_id: &str) -> Option<&'static Locale> {
    locales()
        .iter()
        .find(|locale| locale.locale_id == locale_id)
}

fn locale_by_prefix(prefix: &str) -> Option<&'static Locale> {
    let prefix = prefix.to_ascii_lowercase();
    locales().iter().find(|locale| locale.url_prefix == prefix)
}

fn locale_keys(locale_id: &str) -> &'static toml::Value {
    match locale_id {
        "en-GB" => &EN_GB_KEYS,
        "en-US" => &EN_US_KEYS,
        "fr-FR" => &FR_FR_KEYS,
        "de-DE" => &DE_DE_KEYS,
        "sv-SE" => &SV_SE_KEYS,
        "nb-NO" => &NB_NO_KEYS,
        "nl-NL" => &NL_NL_KEYS,
        "fi-FI" => &FI_FI_KEYS,
        "is-IS" => &IS_IS_KEYS,
        "es-ES" => &ES_ES_KEYS,
        "pt-PT" => &PT_PT_KEYS,
        "it-IT" => &IT_IT_KEYS,
        "ja-JP" => &JA_JP_KEYS,
        "zh-CN" => &ZH_CN_KEYS,
        "zh-TW" => &ZH_TW_KEYS,
        "vi-VN" => &VI_VN_KEYS,
        "th-TH" => &TH_TH_KEYS,
        "hi-IN" => &HI_IN_KEYS,
        "bn-IN" => &BN_IN_KEYS,
        "ta-IN" => &TA_IN_KEYS,
        "eo-001" => &EO_001_KEYS,
        "da-DK" => &DA_DK_KEYS,
        "la-VA" => &LA_VA_KEYS,
        "gsw-CH" => &GSW_CH_KEYS,
        "ko-KR" => &KO_KR_KEYS,
        "ru-RU" => &RU_RU_KEYS,
        "uk-UA" => &UK_UA_KEYS,
        "tr-TR" => &TR_TR_KEYS,
        "lt-LT" => &LT_LT_KEYS,
        "lv-LV" => &LV_LV_KEYS,
        "pl-PL" => &PL_PL_KEYS,
        "el-GR" => &EL_GR_KEYS,
        "hu-HU" => &HU_HU_KEYS,
        "et-EE" => &ET_EE_KEYS,
        "ovd-SE" => &OVD_SE_KEYS,
        "bg-BG" => &BG_BG_KEYS,
        "cs-CZ" => &CS_CZ_KEYS,
        "hr-HR" => &HR_HR_KEYS,
        "be-BY" => &BE_BY_KEYS,
        "ga-IE" => &GA_IE_KEYS,
        "lb-LU" => &LB_LU_KEYS,
        "ro-RO" => &RO_RO_KEYS,
        "sr-RS" => &SR_RS_KEYS,
        "nap-IT" => &NAP_IT_KEYS,
        "sk-SK" => &SK_SK_KEYS,
        "sl-SI" => &SL_SI_KEYS,
        "fy-NL" => &FY_NL_KEYS,
        "se-NO" => &SE_NO_KEYS,
        "scn-IT" => &SCN_IT_KEYS,
        "ar-001" | "ar-AE" | "ar-EG" | "ar-SA" => &AR_001_KEYS,
        "id-ID" => &ID_ID_KEYS,
        "ur-PK" => &UR_PK_KEYS,
        "mr-IN" => &MR_IN_KEYS,
        "jv-ID" => &JV_ID_KEYS,
        "pt-BR" => &PT_PT_KEYS,
        "es-MX" => &ES_ES_KEYS,
        "ms-MY" => &MS_MY_KEYS,
        "fil-PH" => &FIL_PH_KEYS,
        "fa-IR" => &FA_IR_KEYS,
        "he-IL" => &HE_IL_KEYS,
        "sw-KE" => &SW_KE_KEYS,
        "pa-IN" => &PA_IN_KEYS,
        "te-IN" => &TE_IN_KEYS,
        "gu-IN" => &GU_IN_KEYS,
        "kn-IN" => &KN_IN_KEYS,
        "ml-IN" => &ML_IN_KEYS,
        "ne-NP" => &NE_NP_KEYS,
        "si-LK" => &SI_LK_KEYS,
        "my-MM" => &MY_MM_KEYS,
        "km-KH" => &KM_KH_KEYS,
        "lo-LA" => &LO_LA_KEYS,
        "mn-MN" => &MN_MN_KEYS,
        "ha-NG" => &HA_NG_KEYS,
        "yo-NG" => &YO_NG_KEYS,
        "ig-NG" => &IG_NG_KEYS,
        "am-ET" => &AM_ET_KEYS,
        "om-ET" => &OM_ET_KEYS,
        "so-SO" => &SO_SO_KEYS,
        "zu-ZA" => &ZU_ZA_KEYS,
        "af-ZA" => &AF_ZA_KEYS,
        "ca-ES" => &CA_ES_KEYS,
        "eu-ES" => &EU_ES_KEYS,
        "gl-ES" => &GL_ES_KEYS,
        "cy-GB" => &CY_GB_KEYS,
        "sq-AL" => &SQ_AL_KEYS,
        "bs-BA" => &BS_BA_KEYS,
        "mk-MK" => &MK_MK_KEYS,
        "mt-MT" => &MT_MT_KEYS,
        "hy-AM" => &HY_AM_KEYS,
        "ka-GE" => &KA_GE_KEYS,
        "az-AZ" => &AZ_AZ_KEYS,
        "kk-KZ" => &KK_KZ_KEYS,
        "uz-UZ" => &UZ_UZ_KEYS,
        "ky-KG" => &KY_KG_KEYS,
        "tg-TJ" => &TG_TJ_KEYS,
        "tk-TM" => &TK_TM_KEYS,
        "ps-AF" => &PS_AF_KEYS,
        "ckb-IQ" => &CKB_IQ_KEYS,
        "ku-TR" => &KU_TR_KEYS,
        "ti-ER" => &TI_ER_KEYS,
        "rw-RW" => &RW_RW_KEYS,
        "mg-MG" => &MG_MG_KEYS,
        "sn-ZW" => &SN_ZW_KEYS,
        "xh-ZA" => &XH_ZA_KEYS,
        "nl-BE" => &NL_NL_KEYS,
        "fr-BE" | "fr-CA" => &FR_FR_KEYS,
        "en-CA" => &EN_GB_KEYS,
        _ => &EN_EU_KEYS,
    }
}

fn i18n(locale: &'static Locale) -> I18n {
    I18n {
        locale,
        keys: locale_keys(&locale.locale_id),
    }
}

impl I18n {
    fn t(&self, key: &str, fallback: &str) -> String {
        self.keys
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                key.split('.')
                    .try_fold(self.keys, |value, part| value.get(part))
                    .and_then(toml::Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| fallback.to_string())
            })
    }

    fn t_attr(&self, key: &str, fallback: &str) -> String {
        escape_html_attribute(&self.t(key, fallback))
    }

    fn locale_id(&self) -> &str {
        &self.locale.locale_id
    }

    fn html_lang(&self) -> &str {
        &self.locale.html_lang
    }

    fn dir(&self) -> &str {
        self.locale.dir.as_deref().unwrap_or("ltr")
    }
}

fn localized_path(locale: &Locale, path: &str) -> String {
    let path = path.trim_matches('/');
    if locale.locale_id == DEFAULT_LOCALE_ID {
        if path.is_empty() {
            "/".to_string()
        } else {
            format!("/{path}")
        }
    } else if path.is_empty() {
        format!("/{}/", locale.url_prefix)
    } else {
        format!("/{}/{path}", locale.url_prefix)
    }
}

fn split_locale_path(path: &str) -> (&'static Locale, String) {
    let clean = path.trim_matches('/');
    let mut parts = clean.splitn(2, '/');
    let first = parts.next().unwrap_or_default();
    if let Some(locale) = locale_by_prefix(first) {
        return (
            locale,
            parts
                .next()
                .unwrap_or_default()
                .trim_matches('/')
                .to_string(),
        );
    }
    (default_locale(), clean.to_string())
}

#[derive(Clone)]
struct AppState {
    trusted_proxies: TrustedProxies,
    rate_limiter: RateLimiter,
    render_slots: Arc<Semaphore>,
    metrics: Metrics,
    observability: Observability,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_logging();

    let host = std::env::var("PUBLIC_WEBSITE_HOST").unwrap_or_else(|_| DEFAULT_HOST.to_string());
    let port = std::env::var("PORT")
        .ok()
        .and_then(|raw| raw.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let address: SocketAddr = format!("{host}:{port}").parse()?;
    let (observability, telemetry_guard) = Observability::from_env(env!("CARGO_PKG_VERSION"));

    let state = AppState {
        trusted_proxies: TrustedProxies::from_env()?,
        rate_limiter: RateLimiter::default(),
        render_slots: Arc::new(Semaphore::new(RENDER_BUDGET)),
        metrics: Metrics::default(),
        observability,
    };

    let app = app_router(state);

    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(service = SITE_NAME, %address, "listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    telemetry_guard.shutdown();
    Ok(())
}

fn app_router(state: AppState) -> Router {
    let generator = Router::new()
        .route("/", get(index))
        .route("/{locale}", get(localized_index))
        .route("/{locale}/", get(localized_index))
        .route_layer(middleware::from_fn_with_state(
            HtmlPage::Generator,
            add_page_nonce,
        ));
    let info = Router::new()
        .route("/help", get(help_page))
        .route("/docs", get(docs_page))
        .route("/terms", get(terms_page))
        .route("/privacy", get(privacy_page))
        .route("/{locale}/help", get(localized_help_page))
        .route("/{locale}/docs", get(localized_docs_page))
        .route("/{locale}/terms", get(localized_terms_page))
        .route("/{locale}/privacy", get(localized_privacy_page))
        .route_layer(middleware::from_fn_with_state(
            HtmlPage::Info,
            add_page_nonce,
        ));

    // Charge a matched route once, before any path, query or body extraction.
    let quota = |route| middleware::from_fn_with_state((state.clone(), route), rate_limit_gate);
    let avatars = Router::new()
        .route("/v1/avatar", get(query_avatar))
        .route(AVATAR_ENDPOINT, get(query_avatar))
        .route("/avatar/{kind}/{identity}/{format}", get(path_avatar))
        .route_layer(quota(RateLimitRoute::Avatar));
    let telemetry = Router::new()
        .route("/telemetry/page-visible", post(telemetry_page_visible))
        .route("/telemetry/click", post(telemetry_click))
        .route(
            "/telemetry/avatar-generate",
            post(telemetry_avatar_generate),
        )
        .route_layer(quota(RateLimitRoute::Telemetry));

    generator
        .merge(info)
        .merge(avatars)
        .merge(telemetry)
        .route("/docs/openapi.json", get(openapi_json))
        .route("/robots.txt", get(robots_txt))
        .route("/sitemap.xml", get(sitemap_xml))
        .route("/favicon.svg", get(favicon_svg))
        .route("/site.webmanifest", get(site_webmanifest))
        .route(
            "/og.png",
            get(og_png).route_layer(quota(RateLimitRoute::OgImage)),
        )
        .route(
            "/metrics",
            get(metrics_json).route_layer(middleware::from_fn(require_loopback_peer)),
        )
        .route("/healthz", get(healthz))
        .with_state(state.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(middleware::from_fn_with_state(state, observe_request))
        .layer(middleware::from_fn(add_security_headers))
}

fn init_logging() {
    let _ = tracing_subscriber::fmt::try_init();
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::warn!(%error, "failed to listen for ctrl-c");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => tracing::warn!(%error, "failed to listen for sigterm"),
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

#[derive(Clone)]
struct Observability {
    enabled: bool,
    requests: Counter<u64>,
    request_duration: Histogram<f64>,
    page_views: Counter<u64>,
    page_visible: Histogram<f64>,
    outbound_clicks: Counter<u64>,
    ui_actions: Counter<u64>,
    ui_avatar_generations: Counter<u64>,
    avatar_renders: Counter<u64>,
    avatar_generation_duration: Histogram<f64>,
}

#[derive(Debug, Default)]
struct TelemetryGuard {
    meter_provider: Option<SdkMeterProvider>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RequestLabels {
    route: String,
    section: &'static str,
    country: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VisiblePageEvent {
    route: String,
    section: &'static str,
    seconds: u64,
}

impl Observability {
    fn disabled() -> Self {
        Self::from_meter(false)
    }

    fn from_env(service_version: &str) -> (Self, TelemetryGuard) {
        if !otlp_enabled_from_env() {
            return (Self::disabled(), TelemetryGuard::default());
        }

        match init_otel_metrics(service_version) {
            Ok(guard) => (Self::from_meter(true), guard),
            Err(error) => {
                tracing::warn!(%error, "OpenTelemetry disabled after initialization failure");
                (Self::disabled(), TelemetryGuard::default())
            }
        }
    }

    fn enabled(&self) -> bool {
        self.enabled
    }

    fn classify_request(path: &str) -> RequestLabels {
        RequestLabels {
            route: normalize_route(path),
            section: section_for_path(path),
            country: COUNTRY_UNKNOWN,
        }
    }

    fn validate_visible_event(event: VisiblePageEvent) -> Option<VisiblePageEvent> {
        if !is_allowed_visible_route(&event.route) || !is_allowed_visible_section(event.section) {
            return None;
        }
        Some(VisiblePageEvent {
            seconds: event.seconds.min(MAX_VISIBLE_SECONDS),
            ..event
        })
    }

    fn record_request(&self, labels: &RequestLabels, status: StatusCode, elapsed: Duration) {
        if !self.enabled {
            return;
        }
        let attributes = request_attributes(labels, status_class(status));
        self.requests.add(1, &attributes);
        self.request_duration
            .record(elapsed.as_secs_f64(), &attributes);
    }

    fn record_page_view(&self, labels: &RequestLabels) {
        if !self.enabled || !is_page_view_section(labels.section) {
            return;
        }
        self.page_views.add(
            1,
            &[
                KeyValue::new("route", labels.route.clone()),
                KeyValue::new("section", labels.section),
                KeyValue::new("country", labels.country),
            ],
        );
    }

    fn record_visible_page(&self, event: &VisiblePageEvent) {
        if !self.enabled {
            return;
        }
        self.page_visible.record(
            event.seconds as f64,
            &[
                KeyValue::new("route", event.route.clone()),
                KeyValue::new("section", event.section),
            ],
        );
    }

    fn record_click_for_locale(&self, locale: &str, kind: &str, target: &str) {
        if !self.enabled {
            return;
        }
        let attributes = [
            KeyValue::new("kind", kind.to_owned()),
            KeyValue::new("target", target.to_owned()),
            KeyValue::new("locale", locale.to_owned()),
            KeyValue::new("country", COUNTRY_UNKNOWN),
        ];
        if kind == "github" || kind == "outbound" {
            self.outbound_clicks.add(1, &attributes);
        } else {
            self.ui_actions.add(1, &attributes);
        }
    }

    fn record_ui_avatar_generation_for_locale(&self, locale: &str, style: &AvatarTelemetryStyle) {
        if !self.enabled {
            return;
        }
        let mut attributes = avatar_style_attributes("ui", style);
        attributes.push(KeyValue::new("locale", locale.to_owned()));
        self.ui_avatar_generations.add(1, &attributes);
    }

    fn record_avatar_render(
        &self,
        route: &'static str,
        request: &AvatarRequest,
        elapsed: Duration,
    ) {
        if !self.enabled {
            return;
        }
        let style = AvatarTelemetryStyle::from_request(request);
        let attributes = avatar_style_attributes(route, &style);
        self.avatar_renders.add(1, &attributes);
        self.avatar_generation_duration
            .record(elapsed.as_secs_f64(), &attributes);
    }

    fn from_meter(enabled: bool) -> Self {
        let meter = global::meter(OTEL_SERVICE_NAME);
        Self {
            enabled,
            requests: meter
                .u64_counter("hashavatar_website_requests_total")
                .build(),
            request_duration: meter
                .f64_histogram("hashavatar_website_request_duration_seconds")
                .build(),
            page_views: meter
                .u64_counter("hashavatar_website_page_views_total")
                .build(),
            page_visible: meter
                .f64_histogram("hashavatar_website_page_visible_seconds")
                .build(),
            outbound_clicks: meter
                .u64_counter("hashavatar_website_outbound_clicks_total")
                .build(),
            ui_actions: meter
                .u64_counter("hashavatar_website_ui_actions_total")
                .build(),
            ui_avatar_generations: meter
                .u64_counter("hashavatar_website_ui_avatar_generations_total")
                .build(),
            avatar_renders: meter
                .u64_counter("hashavatar_website_avatar_renders_total")
                .build(),
            avatar_generation_duration: meter
                .f64_histogram("hashavatar_website_avatar_generation_duration_seconds")
                .build(),
        }
    }
}

impl TelemetryGuard {
    fn shutdown(self) {
        if let Some(provider) = self.meter_provider
            && let Err(error) = provider.shutdown()
        {
            tracing::warn!(?error, "failed to shutdown meter provider");
        }
    }
}

fn init_otel_metrics(
    _service_version: &str,
) -> Result<TelemetryGuard, Box<dyn std::error::Error + Send + Sync + 'static>> {
    let mut exporter_builder = opentelemetry_otlp::MetricExporter::builder()
        .with_http()
        .with_protocol(Protocol::HttpBinary);
    if let Some(endpoint) = otlp_endpoint_from_env() {
        if !otlp_endpoint_is_secure_or_local(&endpoint) {
            return Err("invalid OTLP endpoint; use HTTPS for remote collectors and omit credentials and fragments".into());
        }
        exporter_builder = exporter_builder.with_endpoint(endpoint);
    }
    let metric_exporter = exporter_builder.build()?;
    let meter_provider = SdkMeterProvider::builder()
        .with_periodic_exporter(metric_exporter)
        .build();
    global::set_meter_provider(meter_provider.clone());
    Ok(TelemetryGuard {
        meter_provider: Some(meter_provider),
    })
}

fn otlp_enabled_from_env() -> bool {
    otlp_enabled_from_vars(|name| std::env::var(name).ok())
}

fn otlp_enabled_from_vars(mut value_for: impl FnMut(&str) -> Option<String>) -> bool {
    for name in [
        "HASHAVATAR_OTLP",
        "HASHAVATAR_OTLP_ENABLED",
        "HASHAVATAR_OTEL_ENABLED",
    ] {
        if let Some(value) = value_for(name).and_then(|value| parse_env_switch(&value)) {
            return value;
        }
    }
    false
}

fn otlp_endpoint_from_env() -> Option<String> {
    [
        "HASHAVATAR_OTLP_ENDPOINT",
        "OTEL_EXPORTER_OTLP_METRICS_ENDPOINT",
        "OTEL_EXPORTER_OTLP_ENDPOINT",
    ]
    .into_iter()
    .find_map(|name| std::env::var(name).ok())
    .map(|value| value.trim().to_string())
    .filter(|value| !value.is_empty())
}

fn otlp_endpoint_is_secure_or_local(endpoint: &str) -> bool {
    let Ok(url) = url::Url::parse(endpoint.trim()) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return false;
    }
    match (url.scheme(), url.host()) {
        ("https", Some(_)) | ("http", Some(url::Host::Domain("localhost"))) => true,
        ("http", Some(url::Host::Ipv4(ip))) => ip.is_loopback(),
        ("http", Some(url::Host::Ipv6(ip))) => normalize_ip(ip.into()).is_loopback(),
        _ => false,
    }
}

fn parse_env_switch(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" | "enabled" | "enable" => Some(true),
        "0" | "false" | "no" | "off" | "disabled" | "disable" => Some(false),
        _ => None,
    }
}

fn normalize_route(path: &str) -> String {
    let raw_clean = path
        .split_once('?')
        .map_or(path, |(without_query, _query)| without_query)
        .trim_matches('/');
    let (_locale, localized_clean) = split_locale_path(raw_clean);
    let clean = localized_clean.trim_matches('/');
    match clean {
        "" => "/".to_string(),
        "help" => "/help".to_string(),
        "docs" => "/docs".to_string(),
        "docs/openapi.json" => "/docs/openapi.json".to_string(),
        "terms" => "/terms".to_string(),
        "privacy" => "/privacy".to_string(),
        "robots.txt" => "/robots.txt".to_string(),
        "sitemap.xml" => "/sitemap.xml".to_string(),
        "favicon.svg" => "/favicon.svg".to_string(),
        "site.webmanifest" => "/site.webmanifest".to_string(),
        "og.png" => "/og.png".to_string(),
        "healthz" => "/healthz".to_string(),
        "metrics" => "/metrics".to_string(),
        "v1/avatar" => "/v1/avatar".to_string(),
        "v1/avatar.webp" => AVATAR_ENDPOINT.to_string(),
        value if value.starts_with("avatar/") => "/avatar/:kind/:identity/:format".to_string(),
        value if value.starts_with("telemetry/") => "/telemetry/:event".to_string(),
        _ => "unknown".to_string(),
    }
}

fn section_for_path(path: &str) -> &'static str {
    let route = normalize_route(path);
    match route.as_str() {
        "/" => "home",
        "/help" | "/docs" | "/docs/openapi.json" => "docs",
        "/terms" | "/privacy" => "legal",
        "/v1/avatar" | AVATAR_ENDPOINT | "/avatar/:kind/:identity/:format" => "avatar",
        "/og.png" => "preview",
        "/robots.txt" | "/sitemap.xml" | "/favicon.svg" | "/site.webmanifest" => "static",
        "/healthz" | "/metrics" => "ops",
        "/telemetry/:event" => "telemetry",
        _ => "not_found",
    }
}

fn request_attributes(labels: &RequestLabels, status_class: &'static str) -> Vec<KeyValue> {
    vec![
        KeyValue::new("route", labels.route.clone()),
        KeyValue::new("section", labels.section),
        KeyValue::new("status_class", status_class),
        KeyValue::new("country", labels.country),
    ]
}

fn status_class(status: StatusCode) -> &'static str {
    match status.as_u16() {
        100..=199 => "1xx",
        200..=299 => "2xx",
        300..=399 => "3xx",
        400..=499 => "4xx",
        500..=599 => "5xx",
        _ => "unknown",
    }
}

fn is_page_view_section(section: &str) -> bool {
    matches!(section, "home" | "docs" | "legal")
}

fn is_allowed_visible_route(route: &str) -> bool {
    matches!(route, "/" | "/help" | "/docs" | "/terms" | "/privacy")
}

fn is_allowed_visible_section(section: &str) -> bool {
    matches!(section, "home" | "docs" | "legal")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AvatarTelemetryStyle {
    kind: AvatarKind,
    background: AvatarBackground,
    accessory: Option<AvatarAccessory>,
    color: AvatarColor,
    expression: AvatarExpression,
    shape: AvatarShape,
    size_bucket: &'static str,
}

impl AvatarTelemetryStyle {
    fn from_request(request: &AvatarRequest) -> Self {
        Self {
            kind: request.kind,
            background: request.background,
            accessory: request.effective_accessory(),
            color: request.color,
            expression: request.effective_expression(),
            shape: request.shape,
            size_bucket: avatar_size_bucket(request.size),
        }
    }
}

fn avatar_style_attributes(route: &'static str, style: &AvatarTelemetryStyle) -> Vec<KeyValue> {
    vec![
        KeyValue::new("route", route),
        KeyValue::new("kind", style.kind.as_str()),
        KeyValue::new("background", style.background.as_str()),
        KeyValue::new("accessory", accessory_name(style.accessory)),
        KeyValue::new("color", style.color.as_str()),
        KeyValue::new("expression", style.expression.as_str()),
        KeyValue::new("shape", style.shape.as_str()),
        KeyValue::new("size_bucket", style.size_bucket),
    ]
}

fn avatar_size_bucket(size: u32) -> &'static str {
    match size {
        0..=127 => "64-127",
        128..=255 => "128-255",
        256..=511 => "256-511",
        _ => "512-1024",
    }
}

#[derive(Clone)]
struct CspNonce(String);

impl CspNonce {
    fn as_str(&self) -> &str {
        &self.0
    }
}

fn generate_csp_nonce() -> Result<CspNonce, getrandom::Error> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)?;

    Ok(CspNonce(hex_string(&bytes)))
}

fn hex_string(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        hex.push(DIGITS[usize::from(byte >> 4)] as char);
        hex.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    hex
}

fn content_security_policy(nonce: &CspNonce) -> String {
    format!(
        "default-src 'self'; base-uri 'none'; object-src 'none'; frame-ancestors 'none'; img-src 'self' data:; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; connect-src 'self'; form-action 'self'",
        nonce = nonce.as_str(),
    )
}

fn static_content_security_policy() -> &'static str {
    "default-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"
}

#[derive(Clone, Copy)]
enum HtmlPage {
    Generator,
    Info,
}

// Only the HTML routes need a nonce. Pass it back to the outer header layer
// so the document and its policy always use the same value.
async fn add_page_nonce(
    State(page): State<HtmlPage>,
    mut request: Request,
    next: Next,
) -> Response {
    let nonce = match generate_csp_nonce() {
        Ok(nonce) => nonce,
        Err(error) => return secure_rng_failure(error),
    };
    request.extensions_mut().insert(nonce.clone());
    let mut response = next.run(request).await;
    if response.status().is_success() {
        response.extensions_mut().insert((page, nonce));
    }
    response
}

async fn add_security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    // Include extractor rejections and missing routes, not just handler errors.
    if response.status().is_client_error() || response.status().is_server_error() {
        apply_no_store(response.headers_mut());
    }
    if let Some((page, nonce)) = response.extensions_mut().remove::<(HtmlPage, CspNonce)>() {
        apply_security_headers(
            response.headers_mut(),
            &content_security_policy(&nonce),
            Some(page),
        );
    } else {
        apply_security_headers(
            response.headers_mut(),
            static_content_security_policy(),
            None,
        );
    }
    response
}

fn apply_security_headers(headers: &mut HeaderMap, csp: &str, page: Option<HtmlPage>) {
    headers.insert(
        header::HeaderName::from_static("content-security-policy"),
        HeaderValue::from_str(csp).unwrap_or_else(|error| {
            tracing::error!(%error, "CSP header value rejected; falling back to static policy");
            HeaderValue::from_static(static_content_security_policy())
        }),
    );
    headers.insert("permissions-policy", HeaderValue::from_static(
        "camera=(), microphone=(), geolocation=(), payment=(), accelerometer=(), gyroscope=(), magnetometer=(), usb=(), serial=(), xr-spatial-tracking=(), clipboard-read=(), screen-wake-lock=(), idle-detection=()",
    ));
    headers.append(
        "permissions-policy",
        HeaderValue::from_static(match page {
            Some(HtmlPage::Generator) => "clipboard-write=(self)",
            _ => "clipboard-write=()",
        }),
    );
    headers.insert(
        header::HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        header::HeaderName::from_static("x-permitted-cross-domain-policies"),
        HeaderValue::from_static("none"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("cross-origin"),
    );
    if page.is_some() {
        apply_no_store(headers);
        headers.insert(
            header::HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        );
    }
    headers.insert(
        header::HeaderName::from_static("strict-transport-security"),
        HeaderValue::from_static("max-age=31536000; includeSubDomains"),
    );
}

async fn require_loopback_peer(
    ConnectInfo(peer_addr): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if !is_loopback_peer(peer_addr) {
        return StatusCode::NOT_FOUND.into_response();
    }
    next.run(request).await
}

fn is_loopback_peer(peer_addr: SocketAddr) -> bool {
    normalize_ip(peer_addr.ip()).is_loopback()
}

fn secure_rng_failure(error: getrandom::Error) -> Response {
    tracing::error!(%error, "secure RNG failure; refusing to generate CSP nonce");
    no_store((StatusCode::SERVICE_UNAVAILABLE, INTERNAL_ERROR_MESSAGE))
}

async fn observe_request(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let method_is_get = request.method() == axum::http::Method::GET;
    let labels = Observability::classify_request(request.uri().path());
    let started = Instant::now();
    let response = next.run(request).await;
    let status = response.status();

    state
        .observability
        .record_request(&labels, status, started.elapsed());
    if method_is_get && status.is_success() {
        state.observability.record_page_view(&labels);
    }

    response
}

async fn index(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
) -> Html<String> {
    Html(render_index_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(default_locale()),
    ))
}

async fn help_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
) -> Html<String> {
    Html(render_help_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(default_locale()),
    ))
}

async fn docs_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
) -> Html<String> {
    Html(render_docs_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(default_locale()),
    ))
}

async fn terms_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
) -> Html<String> {
    Html(render_terms_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(default_locale()),
    ))
}

async fn privacy_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
) -> Html<String> {
    Html(render_privacy_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(default_locale()),
    ))
}

async fn localized_index(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
    Path(locale): Path<String>,
) -> Response {
    let Some(locale) = locale_by_prefix(&locale) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Html(render_index_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(locale),
    ))
    .into_response()
}

async fn localized_help_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
    Path(locale): Path<String>,
) -> Response {
    let Some(locale) = locale_by_prefix(&locale) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Html(render_help_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(locale),
    ))
    .into_response()
}

async fn localized_docs_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
    Path(locale): Path<String>,
) -> Response {
    let Some(locale) = locale_by_prefix(&locale) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Html(render_docs_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(locale),
    ))
    .into_response()
}

async fn localized_terms_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
    Path(locale): Path<String>,
) -> Response {
    let Some(locale) = locale_by_prefix(&locale) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Html(render_terms_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(locale),
    ))
    .into_response()
}

async fn localized_privacy_page(
    State(state): State<AppState>,
    Extension(csp_nonce): Extension<CspNonce>,
    Path(locale): Path<String>,
) -> Response {
    let Some(locale) = locale_by_prefix(&locale) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Html(render_privacy_html(
        &csp_nonce,
        state.observability.enabled(),
        i18n(locale),
    ))
    .into_response()
}

async fn robots_txt() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        format!(
            "User-agent: *\nAllow: /\n\nSitemap: {}/sitemap.xml\n",
            SITE_URL
        ),
    )
}

async fn sitemap_xml() -> impl IntoResponse {
    let urls = ["", "help", "terms", "privacy"]
        .into_iter()
        .flat_map(|slug| {
            locales().iter().map(move |locale| {
                format!(
                    "  <url><loc>{site}{path}</loc></url>",
                    site = SITE_URL,
                    path = localized_path(locale, slug)
                )
            })
        })
        .collect::<Vec<_>>()
        .join("\n");
    (
        [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
{urls}
</urlset>"#
        ),
    )
}

async fn favicon_svg() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")],
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="16" fill="#f7f0e6"/><ellipse cx="32" cy="34" rx="18" ry="16" fill="#8d4dcb"/><polygon points="20,25 24,10 30,24" fill="#4c2d68"/><polygon points="44,25 40,10 34,24" fill="#4c2d68"/><ellipse cx="25" cy="31" rx="4" ry="5" fill="#fcf8ec"/><ellipse cx="39" cy="31" rx="4" ry="5" fill="#fcf8ec"/><ellipse cx="25" cy="31" rx="2" ry="3" fill="#18141c"/><ellipse cx="39" cy="31" rx="2" ry="3" fill="#18141c"/><rect x="22" y="40" width="20" height="5" rx="2" fill="#301218"/></svg>"##.to_string(),
    )
}

async fn site_webmanifest() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/manifest+json; charset=utf-8",
        )],
        Json(serde_json::json!({
            "name": SITE_NAME,
            "short_name": "hashavatar",
            "start_url": "/",
            "display": "standalone",
            "background_color": "#fbf6ee",
            "theme_color": "#d97a42",
            "icons": [{
                "src": "/favicon.svg",
                "sizes": "64x64",
                "type": "image/svg+xml",
                "purpose": "any"
            }]
        })),
    )
}

async fn metrics_json(State(state): State<AppState>) -> impl IntoResponse {
    (StatusCode::OK, Json(state.metrics.snapshot()))
}

async fn openapi_json() -> impl IntoResponse {
    Json(openapi_document())
}

struct AvatarChoice {
    name: &'static str,
    default: &'static str,
    values: Vec<&'static str>,
}

// Help and OpenAPI use the same options as the renderer and the demo.
fn avatar_choices() -> [AvatarChoice; 8] {
    let choice = |name, default, values| AvatarChoice {
        name,
        default,
        values,
    };
    [
        choice(
            "algorithm",
            DEFAULT_HASH_ALGORITHM,
            vec![DEFAULT_HASH_ALGORITHM],
        ),
        choice(
            "kind",
            AvatarKind::Cat.as_str(),
            AvatarKind::ALL.map(|kind| kind.as_str()).to_vec(),
        ),
        choice(
            "background",
            AvatarBackground::Themed.as_str(),
            AvatarBackground::ALL.map(|bg| bg.as_str()).to_vec(),
        ),
        choice(
            "accessory",
            accessory_name(DEFAULT_ACCESSORY),
            accessory_catalog_names(),
        ),
        choice(
            "color",
            DEFAULT_COLOR.as_str(),
            AvatarColor::ALL.map(|color| color.as_str()).to_vec(),
        ),
        choice(
            "expression",
            DEFAULT_EXPRESSION.as_str(),
            AvatarExpression::ALL
                .map(|expression| expression.as_str())
                .to_vec(),
        ),
        choice(
            "shape",
            DEFAULT_SHAPE.as_str(),
            AvatarShape::ALL.map(|shape| shape.as_str()).to_vec(),
        ),
        choice("format", "webp", vec!["webp"]),
    ]
}

fn openapi_document() -> serde_json::Value {
    let identity = format!(
        "Public identifier, 1-{MAX_ID_BYTES} UTF-8 bytes after trimming. Visible in the URL."
    );
    let namespace = |name, default| {
        serde_json::json!({
            "name": name, "in": "query",
            "schema": {"type": "string", "default": default, "pattern": "^[A-Za-z0-9_-]+$",
                       "maxLength": MAX_NAMESPACE_COMPONENT_BYTES}
        })
    };
    let validator = serde_json::json!({
        "name": "If-None-Match", "in": "header", "schema": {"type": "string"},
        "description": "Supply a previous ETag to revalidate the cached WebP."
    });
    let mut parameters = vec![
        serde_json::json!({
            "name": "id", "in": "query", "description": identity,
            "schema": {"type": "string", "default": DEFAULT_ID, "minLength": 1}
        }),
        namespace("tenant", DEFAULT_NAMESPACE_TENANT),
        namespace("style_version", DEFAULT_NAMESPACE_STYLE),
    ];
    parameters.extend(avatar_choices().map(|choice| {
        serde_json::json!({
            "name": choice.name, "in": "query",
            "schema": {"type": "string", "default": choice.default, "enum": choice.values}
        })
    }));
    parameters.push(serde_json::json!({
        "name": "size", "in": "query",
        "schema": {"type": "integer", "minimum": MIN_SIZE, "maximum": MAX_SIZE, "default": DEFAULT_SIZE}
    }));
    parameters.push(validator.clone());
    let retry_headers = serde_json::json!({
        "Retry-After": {
            "description": "Seconds to wait before requesting another avatar",
            "schema": {"type": "integer", "minimum": 1}
        }
    });
    let responses = serde_json::json!({
        "200": {"description": "WebP avatar", "content": {"image/webp": {}},
                "headers": {"ETag": {"schema": {"type":"string"}}}},
        "304": {"description": "Not modified"},
        "308": {
            "description": "Use the canonical image URL for GET and HEAD. No image was rendered.",
            "headers": {"Location": {"description": "Same-origin image path and query", "schema": {"type": "string", "format": "uri-reference"}}}
        },
        "400": {"description": "Invalid, unknown or repeated avatar parameters"},
        "408": {"description": "Generation timed out"},
        "429": {"description": "Rate limit exceeded", "headers": retry_headers},
        "500": {"description": "Internal server error"},
        "503": {"description": "Insufficient render capacity", "headers": retry_headers}
    });
    let query = serde_json::json!({
        "summary": "Generate a WebP avatar",
        "description": "Only the listed query parameters are supported. Supply each at most once.",
        "parameters": parameters,
        "responses": responses
    });
    serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "hashavatar.app API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Public WebP avatars. All three image routes share one rate limit, including invalid requests. Keep the full query string in cache keys."
        },
        "servers": [{ "url": SITE_URL }],
        "paths": {
            (AVATAR_ENDPOINT): {"get": query},
            "/v1/avatar": {"get": query},
            "/avatar/{kind}/{identity}/{format}": {
                "get": {
                    "summary": "Path-style avatar URL",
                    "description": format!("Uses the default style, tenant {DEFAULT_NAMESPACE_TENANT}, style_version {DEFAULT_NAMESPACE_STYLE} and size {DEFAULT_SIZE}. Does not accept query parameters."),
                    "parameters": [
                        {"name":"kind","in":"path","required":true,"schema":{"type":"string","enum":AvatarKind::ALL.map(|kind| kind.as_str())}},
                        {"name":"identity","in":"path","required":true,"description":identity,"schema":{"type":"string","minLength":1}},
                        {"name":"format","in":"path","required":true,"schema":{"type":"string","enum":["webp"]}},
                        validator
                    ],
                    "responses": responses
                }
            },
        }
    })
}

async fn og_png(
    State(state): State<AppState>,
    uri: Uri,
    query: Result<Query<OgQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return bad_request("invalid Open Graph image query");
    };

    let title_id = query
        .id
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|| DEFAULT_ID.to_string());
    if let Err(message) = validate_identity(&title_id) {
        return bad_request(&message);
    }

    let tenant = query
        .tenant
        .as_deref()
        .unwrap_or(DEFAULT_NAMESPACE_TENANT)
        .to_string();
    let style_version = query
        .style_version
        .as_deref()
        .unwrap_or(DEFAULT_NAMESPACE_STYLE)
        .to_string();
    if validate_namespace_component("tenant", &tenant).is_err()
        || validate_namespace_component("style_version", &style_version).is_err()
    {
        return bad_request(INVALID_NAMESPACE_MESSAGE);
    }

    let lead_kind = match parse_avatar_option(
        query.kind.as_deref(),
        AvatarKind::Monster,
        INVALID_AVATAR_KIND_MESSAGE,
    ) {
        Ok(kind) => kind,
        Err(message) => return bad_request(&message),
    };

    let canonical = og_image_url(&title_id, &tenant, &style_version, lead_kind);
    if let Some(redirect) = canonical_redirect(&uri, &canonical) {
        return redirect;
    }

    let render_permit = match state.render_slots.try_acquire_many_owned(OG_RENDER_UNITS) {
        Ok(permit) => permit,
        Err(_) => return server_busy(),
    };
    let render = tokio::task::spawn_blocking(move || {
        let _render_permit = render_permit;
        build_og_png_bytes(&title_id, &tenant, &style_version, lead_kind)
    });
    let bytes = match tokio::time::timeout(Duration::from_millis(OG_TIMEOUT_MS), render).await {
        Ok(Ok(Ok(bytes))) => bytes,
        Ok(Ok(Err(error))) => return error.into_response(),
        Ok(Err(error)) => return internal_error(error),
        Err(_) => return request_timeout("Open Graph image generation timed out"),
    };

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        bytes,
    )
        .into_response()
}

enum OgPngError {
    BadRequest(&'static str),
    Internal(String),
}

impl OgPngError {
    fn into_response(self) -> Response {
        match self {
            Self::BadRequest(message) => bad_request(message),
            Self::Internal(message) => internal_error(message),
        }
    }
}

fn build_og_png_bytes(
    title_id: &str,
    tenant: &str,
    style_version: &str,
    lead_kind: AvatarKind,
) -> Result<Vec<u8>, OgPngError> {
    let mut canvas: RgbaImage = ImageBuffer::from_pixel(1200, 630, Rgba([251, 246, 238, 255]));
    draw_rect(&mut canvas, 0, 0, 1200, 630, Rgba([242, 236, 228, 255]));
    draw_circle(&mut canvas, 160, 140, 180, Rgba([255, 214, 170, 180]));
    draw_circle(&mut canvas, 1030, 500, 150, Rgba([217, 122, 66, 70]));

    for (idx, kind) in [lead_kind, AvatarKind::Robot, AvatarKind::Ghost]
        .into_iter()
        .enumerate()
    {
        let identity = AvatarIdentity::with_namespace(tenant, style_version, title_id)
            .map_err(|_| OgPngError::BadRequest(INVALID_AVATAR_RENDER_MESSAGE))?;
        let style = AvatarStyle::new(
            kind,
            if idx == 1 {
                AvatarBackground::White
            } else {
                AvatarBackground::Themed
            },
            AvatarShape::Square,
        );
        let rendered = HashavatarRequest::builder(identity)
            .size(220, 220)
            .style(style)
            .prepare()
            .and_then(|prepared| prepared.render_rgba())
            .map_err(|_| OgPngError::BadRequest(INVALID_AVATAR_RENDER_MESSAGE))?;
        let avatar =
            RgbaImage::from_raw(rendered.width(), rendered.height(), rendered.into_pixels())
                .ok_or_else(|| {
                    OgPngError::Internal(
                        "canonical avatar dimensions did not match its pixels".to_string(),
                    )
                })?;
        overlay(&mut canvas, &avatar, 110 + idx as u32 * 260, 180)
            .map_err(|error| OgPngError::Internal(error.to_string()))?;
    }

    use image::ImageEncoder;
    let mut buf = Vec::new();
    image::codecs::png::PngEncoder::new(&mut buf)
        .write_image(
            canvas.as_raw(),
            canvas.width(),
            canvas.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| OgPngError::Internal(error.to_string()))?;
    Ok(buf)
}

async fn healthz() -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "ok",
        })),
    )
}

#[derive(Debug, Deserialize)]
struct VisibleTelemetryPayload {
    route: String,
    section: String,
    locale: String,
    seconds: u64,
}

#[derive(Debug, Deserialize)]
struct ClickTelemetryPayload {
    kind: String,
    target: String,
    locale: String,
}

#[derive(Debug, Deserialize)]
struct AvatarGenerateTelemetryPayload {
    locale: String,
    kind: String,
    background: String,
    accessory: String,
    color: String,
    expression: String,
    shape: String,
    size: u32,
}

async fn telemetry_page_visible(
    State(state): State<AppState>,
    Json(payload): Json<VisibleTelemetryPayload>,
) -> Response {
    if !state.observability.enabled() {
        return StatusCode::ACCEPTED.into_response();
    }

    let section = match visible_section_from_str(&payload.section) {
        Some(section) => section,
        None => return bad_request("invalid telemetry event"),
    };
    if !is_allowed_locale_id(&payload.locale) {
        return bad_request("invalid telemetry event");
    }
    let event = VisiblePageEvent {
        route: normalize_route(&payload.route),
        section,
        seconds: payload.seconds,
    };
    match Observability::validate_visible_event(event) {
        Some(event) => {
            state.observability.record_visible_page(&event);
            StatusCode::ACCEPTED.into_response()
        }
        None => bad_request("invalid telemetry event"),
    }
}

async fn telemetry_click(
    State(state): State<AppState>,
    Json(payload): Json<ClickTelemetryPayload>,
) -> Response {
    if !is_allowed_click(&payload.kind, &payload.target) || !is_allowed_locale_id(&payload.locale) {
        return bad_request("invalid telemetry event");
    }
    state
        .observability
        .record_click_for_locale(&payload.locale, &payload.kind, &payload.target);
    StatusCode::ACCEPTED.into_response()
}

async fn telemetry_avatar_generate(
    State(state): State<AppState>,
    Json(payload): Json<AvatarGenerateTelemetryPayload>,
) -> Response {
    let style = match avatar_telemetry_style_from_payload(&payload) {
        Ok(style) => style,
        Err(message) => return bad_request(message),
    };
    state
        .observability
        .record_ui_avatar_generation_for_locale(&payload.locale, &style);
    StatusCode::ACCEPTED.into_response()
}

fn is_allowed_locale_id(locale_id: &str) -> bool {
    locale_by_id(locale_id).is_some()
}

fn visible_section_from_str(section: &str) -> Option<&'static str> {
    match section {
        "home" => Some("home"),
        "docs" => Some("docs"),
        "legal" => Some("legal"),
        _ => None,
    }
}

fn is_allowed_click(kind: &str, target: &str) -> bool {
    matches!(
        (kind, target),
        ("github", "repository")
            | ("outbound", "crate")
            | ("action", "copy-url")
            | ("action", "download")
            | ("action", "open-raw")
            | ("action", "preset-card")
            | ("action", "preset-prev")
            | ("action", "preset-next")
    )
}

fn avatar_telemetry_style_from_payload(
    payload: &AvatarGenerateTelemetryPayload,
) -> Result<AvatarTelemetryStyle, &'static str> {
    if !(MIN_SIZE..=MAX_SIZE).contains(&payload.size) {
        return Err("invalid telemetry event");
    }
    if !is_allowed_locale_id(&payload.locale) {
        return Err("invalid telemetry event");
    }

    let kind = AvatarKind::from_avatar_name(&payload.kind).ok_or("invalid telemetry event")?;
    let background =
        AvatarBackground::from_avatar_name(&payload.background).ok_or("invalid telemetry event")?;
    let mut accessory =
        parse_accessory_name(&payload.accessory).ok_or("invalid telemetry event")?;
    let color = AvatarColor::from_avatar_name(&payload.color).ok_or("invalid telemetry event")?;
    let mut expression =
        AvatarExpression::from_avatar_name(&payload.expression).ok_or("invalid telemetry event")?;
    let shape = AvatarShape::from_avatar_name(&payload.shape).ok_or("invalid telemetry event")?;

    let capabilities = kind.capabilities();
    if accessory.is_some_and(|value| !capabilities.supports_accessory_slot(value.slot())) {
        accessory = None;
    }
    if !capabilities.supports_expressions() {
        expression = DEFAULT_EXPRESSION;
    }

    Ok(AvatarTelemetryStyle {
        kind,
        background,
        accessory,
        color,
        expression,
        shape,
        size_bucket: avatar_size_bucket(payload.size),
    })
}

#[derive(Clone, Copy)]
enum RateLimitRoute {
    Avatar,
    OgImage,
    Telemetry,
}

impl RateLimitRoute {
    fn as_str(self) -> &'static str {
        match self {
            Self::Avatar => "avatar",
            Self::OgImage => "og-image",
            Self::Telemetry => "telemetry",
        }
    }

    fn limit(self) -> u32 {
        match self {
            Self::Avatar => 240,
            Self::OgImage => 60,
            Self::Telemetry => 120,
        }
    }
}

#[derive(Clone)]
struct RateLimiter {
    shards: Arc<Vec<Mutex<RateLimiterState>>>,
}

#[derive(Clone, Copy)]
struct RateBucket {
    window_start: Instant,
    previous_count: u32,
    current_count: u32,
}

struct RateLimiterState {
    buckets: LruCache<String, RateBucket>,
}

impl RateLimiterState {
    fn new(capacity: usize) -> Self {
        let capacity =
            NonZeroUsize::new(capacity.max(1)).expect("rate limiter capacity is nonzero");
        Self {
            buckets: LruCache::new(capacity),
        }
    }

    fn bucket_for(&mut self, key: String, now: Instant) -> &mut RateBucket {
        if self.buckets.get(&key).is_none() {
            self.buckets.push(
                key.clone(),
                RateBucket {
                    window_start: now,
                    previous_count: 0,
                    current_count: 0,
                },
            );
        }

        self.buckets
            .get_mut(&key)
            .expect("rate limiter bucket is present after insertion")
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.buckets.len()
    }
}

#[derive(Clone, Default)]
struct TrustedProxies {
    networks: Arc<Vec<IpNet>>,
}

impl TrustedProxies {
    fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        match std::env::var(TRUSTED_PROXIES_ENV) {
            Ok(raw) => Self::parse(&raw)
                .map_err(|message| format!("{TRUSTED_PROXIES_ENV}: {message}").into()),
            Err(std::env::VarError::NotPresent) => Ok(Self::default()),
            Err(error) => Err(Box::new(error)),
        }
    }

    fn parse(raw: &str) -> Result<Self, String> {
        let mut networks = Vec::new();
        for value in raw.split([',', ' ', '\n', '\t']) {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }

            let network = value
                .parse::<IpNet>()
                .or_else(|_| value.parse::<IpAddr>().map(IpNet::from))
                .map_err(|_| format!("invalid trusted proxy address or CIDR: {value}"))?;
            networks.push(network);
        }

        Ok(Self {
            networks: Arc::new(networks),
        })
    }

    fn contains(&self, ip: IpAddr) -> bool {
        let ip = normalize_ip(ip);
        self.networks.iter().any(|network| network.contains(&ip))
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::with_capacity(MAX_RATE_LIMIT_BUCKETS)
    }
}

impl RateLimiter {
    fn with_capacity(capacity: usize) -> Self {
        let shard_count = RATE_LIMIT_SHARDS.min(capacity.max(1));
        let per_shard_capacity = capacity.max(1).div_ceil(shard_count);
        let shards = (0..shard_count)
            .map(|_| Mutex::new(RateLimiterState::new(per_shard_capacity)))
            .collect();

        Self {
            shards: Arc::new(shards),
        }
    }

    async fn check(&self, key: String, limit: u32) -> Result<(), u64> {
        let now = Instant::now();
        self.check_at(key, limit, now).await
    }

    async fn check_at(&self, key: String, limit: u32, now: Instant) -> Result<(), u64> {
        let shard_index = self.shard_index_for(&key);
        let mut buckets = self.shards[shard_index].lock().await;
        let bucket = buckets.bucket_for(key, now);

        let window_nanos = RATE_LIMIT_WINDOW.as_nanos();
        let mut elapsed = now.duration_since(bucket.window_start);
        if elapsed >= RATE_LIMIT_WINDOW + RATE_LIMIT_WINDOW {
            bucket.window_start = now;
            bucket.previous_count = 0;
            bucket.current_count = 0;
            elapsed = Duration::ZERO;
        } else if elapsed >= RATE_LIMIT_WINDOW {
            bucket.window_start += RATE_LIMIT_WINDOW;
            bucket.previous_count = bucket.current_count;
            bucket.current_count = 0;
            elapsed = now.duration_since(bucket.window_start);
        }

        let remaining_nanos = RATE_LIMIT_WINDOW.saturating_sub(elapsed).as_nanos();
        let effective_scaled = u128::from(bucket.previous_count) * remaining_nanos
            + u128::from(bucket.current_count) * window_nanos;
        let limit_scaled = u128::from(limit) * window_nanos;
        if effective_scaled >= limit_scaled {
            // Once the window rolls over, previous traffic decays continuously.
            // Wait until the weighted count is strictly below the limit, not
            // necessarily until the next rollover. Round up for Retry-After.
            let blocked_nanos = if bucket.current_count >= limit {
                remaining_nanos
            } else {
                (effective_scaled - limit_scaled) / u128::from(bucket.previous_count)
            };
            let seconds = blocked_nanos / Duration::from_secs(1).as_nanos() + 1;
            return Err(u64::try_from(seconds).unwrap_or(RATE_LIMIT_WINDOW.as_secs()));
        }
        bucket.current_count = bucket.current_count.saturating_add(1);
        Ok(())
    }

    fn shard_index_for(&self, key: &str) -> usize {
        stable_shard_hash(key) as usize % self.shards.len()
    }

    #[cfg(test)]
    async fn len(&self) -> usize {
        let mut len = 0;
        for shard in self.shards.iter() {
            len += shard.lock().await.len();
        }
        len
    }
}

#[derive(Default, Clone)]
struct Metrics {
    requests_total: Arc<AtomicU64>,
    avatar_rendered_total: Arc<AtomicU64>,
    limited_total: Arc<AtomicU64>,
    generation_millis_total: Arc<AtomicU64>,
    format_webp_total: Arc<AtomicU64>,
    format_png_total: Arc<AtomicU64>,
    format_jpeg_total: Arc<AtomicU64>,
    format_gif_total: Arc<AtomicU64>,
    format_svg_total: Arc<AtomicU64>,
}

fn stable_shard_hash(key: &str) -> u64 {
    let digest = Sha256::digest(key.as_bytes());
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(bytes)
}

#[derive(Serialize)]
struct MetricsSnapshot {
    requests_total: u64,
    avatar_rendered_total: u64,
    limited_total: u64,
    generation_millis_total: u64,
    formats: serde_json::Value,
}

impl Metrics {
    fn increment_format(&self, format: &str) {
        match format {
            "webp" => {
                self.format_webp_total.fetch_add(1, Ordering::Relaxed);
            }
            "png" => {
                self.format_png_total.fetch_add(1, Ordering::Relaxed);
            }
            "jpg" => {
                self.format_jpeg_total.fetch_add(1, Ordering::Relaxed);
            }
            "gif" => {
                self.format_gif_total.fetch_add(1, Ordering::Relaxed);
            }
            "svg" => {
                self.format_svg_total.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }

    fn observe_generation(&self, duration: Duration) {
        let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        self.generation_millis_total
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some(current.saturating_add(millis))
            })
            .ok();
    }

    fn snapshot(&self) -> MetricsSnapshot {
        MetricsSnapshot {
            requests_total: self.requests_total.load(Ordering::Relaxed),
            avatar_rendered_total: self.avatar_rendered_total.load(Ordering::Relaxed),
            limited_total: self.limited_total.load(Ordering::Relaxed),
            generation_millis_total: self.generation_millis_total.load(Ordering::Relaxed),
            formats: serde_json::json!({
                "webp": self.format_webp_total.load(Ordering::Relaxed),
                "png": self.format_png_total.load(Ordering::Relaxed),
                "jpg": self.format_jpeg_total.load(Ordering::Relaxed),
                "gif": self.format_gif_total.load(Ordering::Relaxed),
                "svg": self.format_svg_total.load(Ordering::Relaxed),
            }),
        }
    }
}

async fn rate_limit_gate(
    State((state, route)): State<(AppState, RateLimitRoute)>,
    request: Request,
    next: Next,
) -> Response {
    let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>() else {
        return internal_error("missing peer address for rate limit");
    };
    if let Err(response) = enforce_limits(&state, request.headers(), peer.ip(), route).await {
        return *response;
    }

    next.run(request).await
}

async fn enforce_limits(
    state: &AppState,
    headers: &HeaderMap,
    peer_ip: IpAddr,
    route: RateLimitRoute,
) -> Result<(), Box<Response>> {
    let ip = client_ip(headers, peer_ip, &state.trusted_proxies);
    let key = rate_limit_key(route, &ip);
    match state.rate_limiter.check(key, route.limit()).await {
        Ok(()) => Ok(()),
        Err(retry_after_secs) => {
            state.metrics.limited_total.fetch_add(1, Ordering::Relaxed);
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                "rate limit exceeded, please retry shortly".to_string(),
            )
                .into_response();
            response.headers_mut().insert(
                header::RETRY_AFTER,
                HeaderValue::from_str(&retry_after_secs.to_string())
                    .unwrap_or_else(|_| HeaderValue::from_static("60")),
            );
            response.headers_mut().insert(
                header::HeaderName::from_static("x-ratelimit-limit"),
                HeaderValue::from_str(&route.limit().to_string())
                    .unwrap_or_else(|_| HeaderValue::from_static("0")),
            );
            response.headers_mut().insert(
                header::HeaderName::from_static("x-ratelimit-remaining"),
                HeaderValue::from_static("0"),
            );
            response.headers_mut().insert(
                header::HeaderName::from_static("x-ratelimit-reset"),
                HeaderValue::from_str(&retry_after_secs.to_string())
                    .unwrap_or_else(|_| HeaderValue::from_static("60")),
            );
            apply_no_store(response.headers_mut());
            Err(Box::new(response))
        }
    }
}

fn rate_limit_key(route: RateLimitRoute, ip: &str) -> String {
    format!("{}:{ip}", route.as_str())
}

fn client_ip(headers: &HeaderMap, peer_ip: IpAddr, trusted_proxies: &TrustedProxies) -> String {
    let peer_ip = normalize_ip(peer_ip);
    if !trusted_proxies.contains(peer_ip) {
        return rate_limit_ip_identity(peer_ip);
    }
    rate_limit_ip_identity(forwarded_client_ip(headers, trusted_proxies).unwrap_or(peer_ip))
}

fn forwarded_client_ip(headers: &HeaderMap, trusted_proxies: &TrustedProxies) -> Option<IpAddr> {
    if !headers.contains_key("x-forwarded-for") {
        let name = ["cf-connecting-ip", "x-real-ip"]
            .into_iter()
            .find(|name| headers.contains_key(*name))?;
        return single_ip_header(headers, name).filter(|ip| is_global_client_ip(*ip));
    }

    // Repeated fields form one chain. Nothing to the left of the first
    // untrusted or malformed hop is authoritative, even on a private network.
    for value in headers.get_all("x-forwarded-for").iter().rev() {
        for candidate in value.to_str().ok()?.rsplit(',') {
            let ip = normalize_ip(candidate.trim().parse().ok()?);
            if trusted_proxies.contains(ip) {
                continue;
            }
            let private = match ip {
                IpAddr::V4(ip) => ip.is_private(),
                IpAddr::V6(ip) => ip.is_unique_local(),
            };
            return (private || is_global_client_ip(ip)).then_some(ip);
        }
    }
    None
}

fn rate_limit_ip_identity(ip: IpAddr) -> String {
    match normalize_ip(ip) {
        IpAddr::V6(ip) if !ip.is_loopback() => {
            let mut octets = ip.octets();
            octets[8..].fill(0);
            format!("{}/64", Ipv6Addr::from(octets))
        }
        ip => ip.to_string(),
    }
}

fn is_global_client_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, d] = ip.octets();
            if ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_documentation()
                || ip.is_multicast()
            {
                return false;
            }

            if a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b))
                || (a == 198 && (18..=19).contains(&b))
                || (a == 192 && b == 0 && c == 0 && d == 0)
            {
                return false;
            }

            true
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
                return false;
            }

            if (segments[0] & 0xfe00) == 0xfc00
                || (segments[0] & 0xffc0) == 0xfe80
                || (segments[0] == 0x2001 && segments[1] == 0x0db8)
            {
                return false;
            }

            true
        }
    }
}

fn single_ip_header(headers: &HeaderMap, header_name: &'static str) -> Option<IpAddr> {
    let mut values = headers.get_all(header_name).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()?.trim().parse().ok().map(normalize_ip)
}

fn normalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(ipv6) => ipv6
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(ipv6)),
        IpAddr::V4(_) => ip,
    }
}

async fn query_avatar(
    State(state): State<AppState>,
    uri: Uri,
    headers: HeaderMap,
    query: Result<Query<AvatarQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return bad_request("invalid avatar query");
    };
    let request = match AvatarRequest::from_query(query) {
        Ok(request) => request,
        Err(message) => return bad_request(&message),
    };

    serve_avatar(state, request, &uri, &headers).await
}

async fn path_avatar(
    State(state): State<AppState>,
    uri: Uri,
    headers: HeaderMap,
    path: Result<Path<PathAvatar>, PathRejection>,
) -> Response {
    let Ok(Path(path)) = path else {
        return bad_request("invalid avatar path");
    };
    if uri.query().is_some_and(|query| !query.is_empty()) {
        return bad_request("avatar path does not accept query parameters");
    }
    let kind = match AvatarKind::from_avatar_name(&path.kind) {
        Some(kind) => kind,
        None => return bad_request("unsupported avatar kind"),
    };
    let format = match AvatarRequestFormat::from_str(&path.format) {
        Ok(format) => format,
        Err(_) => return bad_request(INVALID_AVATAR_FORMAT_MESSAGE),
    };

    let request = AvatarRequest {
        identity: path.identity,
        kind,
        format,
        ..AvatarRequest::default()
    };
    if let Err(message) = request.validate() {
        return bad_request(&message);
    }

    serve_avatar(state, request, &uri, &headers).await
}

async fn serve_avatar(
    state: AppState,
    request: AvatarRequest,
    uri: &Uri,
    request_headers: &HeaderMap,
) -> Response {
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    if let Some(redirect) = canonical_redirect(uri, &request.canonical_url()) {
        return redirect;
    }

    let started = Instant::now();
    let asset = match generate_avatar_asset(state.render_slots, request.clone()).await {
        Ok(asset) => asset,
        Err(response) => return *response,
    };

    state
        .metrics
        .avatar_rendered_total
        .fetch_add(1, Ordering::Relaxed);
    let elapsed = started.elapsed();
    state.metrics.observe_generation(elapsed);
    state
        .observability
        .record_avatar_render("avatar", &request, elapsed);

    let format_name = request.format.as_str();
    state.metrics.increment_format(format_name);

    let etag = etag_for(asset.bytes());
    let mut headers = cache_headers(&etag);
    if matches_if_none_match(request_headers, &etag) {
        // A 304 describes the cached image, not the empty response body.
        headers.insert(
            header::CONTENT_LENGTH,
            HeaderValue::from(asset.metadata().encoded_len()),
        );
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(asset.metadata().media_type()),
    );
    (StatusCode::OK, headers, asset.into_bytes()).into_response()
}

fn render_units(size: u32) -> u32 {
    match size {
        ..=256 => 1,
        257..=512 => 2,
        _ => 4,
    }
}

async fn generate_avatar_asset(
    slots: Arc<Semaphore>,
    request: AvatarRequest,
) -> Result<EncodedAvatar, Box<Response>> {
    let render_permit = slots
        .try_acquire_many_owned(render_units(request.size))
        .map_err(|_| Box::new(server_busy()))?;
    // A timed-out or disconnected caller must not release a running render's units.
    let render = tokio::task::spawn_blocking(move || {
        let _render_permit = render_permit;
        build_avatar_asset(&request)
    });
    match tokio::time::timeout(Duration::from_millis(AVATAR_TIMEOUT_MS), render).await {
        Ok(Ok(Ok(asset))) => Ok(asset),
        Ok(Ok(Err(message))) => Err(Box::new(bad_request(&message))),
        Ok(Err(error)) => Err(Box::new(internal_error(error))),
        Err(_) => Err(Box::new(request_timeout("avatar generation timed out"))),
    }
}

fn build_avatar_asset(request: &AvatarRequest) -> Result<EncodedAvatar, String> {
    let prepared = prepare_avatar_request(request)?;
    encode(&prepared, AvatarOutputFormat::WebP)
        .map_err(|_| INVALID_AVATAR_RENDER_MESSAGE.to_string())
}

fn prepare_avatar_request(request: &AvatarRequest) -> Result<PreparedAvatar, String> {
    let identity = request.identity.trim();
    validate_identity(identity)?;
    validate_namespace_component("tenant", &request.namespace_tenant)?;
    validate_namespace_component("style_version", &request.namespace_style)?;

    if !(MIN_SIZE..=MAX_SIZE).contains(&request.size) {
        return Err(format!("size must be between {MIN_SIZE} and {MAX_SIZE}"));
    }

    let identity = AvatarIdentity::with_namespace(
        &request.namespace_tenant,
        &request.namespace_style,
        identity,
    )
    .map_err(|_| INVALID_AVATAR_RENDER_MESSAGE.to_string())?;
    let style = request.avatar_style()?;
    HashavatarRequest::builder(identity)
        .size(request.size, request.size)
        .style(style)
        .prepare()
        .map_err(|_| INVALID_AVATAR_RENDER_MESSAGE.to_string())
}

fn cache_headers(etag: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400, s-maxage=31536000, immutable"),
    );
    headers.insert(
        HeaderName::cdn_cache_control(),
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        HeaderName::cloudflare_cache_control(),
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(etag).unwrap_or_else(|_| HeaderValue::from_static("\"avatar\"")),
    );
    headers
}

fn etag_for(bytes: &[u8]) -> String {
    // A strong validator must change if the encoder changes the actual WebP bytes.
    format!("\"{}\"", hex_string(&Sha256::digest(bytes)))
}

fn matches_if_none_match(headers: &HeaderMap, etag: &str) -> bool {
    // GET and HEAD use weak comparison. Our quoted hex tags never contain commas.
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag)
}

fn validate_identity(identity: &str) -> Result<(), String> {
    if identity.is_empty() {
        return Err("missing identity".to_string());
    }
    if identity.len() > MAX_ID_BYTES {
        return Err(format!(
            "identity must be at most {MAX_ID_BYTES} bytes; send a stable internal id or one-way hash"
        ));
    }
    Ok(())
}

fn validate_namespace_component(name: &str, value: &str) -> Result<(), String> {
    if !is_valid_namespace_component(value) {
        return Err(format!(
            "{name} must be 1-{MAX_NAMESPACE_COMPONENT_BYTES} ASCII letters, digits, hyphens, or underscores"
        ));
    }
    Ok(())
}

fn validate_hash_algorithm(value: Option<&str>) -> Result<(), String> {
    match value.map(str::trim) {
        Some(raw) if !raw.is_empty() && !raw.eq_ignore_ascii_case(DEFAULT_HASH_ALGORITHM) => {
            Err(INVALID_HASH_ALGORITHM_MESSAGE.to_string())
        }
        _ => Ok(()),
    }
}

trait AvatarNamedOption: Sized {
    fn from_avatar_name(value: &str) -> Option<Self>;
}

macro_rules! impl_avatar_named_option {
    ($type:ty) => {
        impl AvatarNamedOption for $type {
            fn from_avatar_name(value: &str) -> Option<Self> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|candidate| candidate.as_str().eq_ignore_ascii_case(value))
            }
        }
    };
}

impl_avatar_named_option!(AvatarKind);
impl_avatar_named_option!(AvatarBackground);
impl_avatar_named_option!(AvatarColor);
impl_avatar_named_option!(AvatarExpression);
impl_avatar_named_option!(AvatarShape);

fn parse_avatar_option<T>(
    value: Option<&str>,
    default: T,
    invalid_message: &'static str,
) -> Result<T, String>
where
    T: AvatarNamedOption,
{
    match value.map(str::trim) {
        Some(raw) if !raw.is_empty() => {
            T::from_avatar_name(raw).ok_or_else(|| invalid_message.to_string())
        }
        _ => Ok(default),
    }
}

fn parse_accessory_name(value: &str) -> Option<Option<AvatarAccessory>> {
    if value.eq_ignore_ascii_case("none") {
        return Some(None);
    }
    AvatarAccessory::ALL
        .iter()
        .copied()
        .find(|candidate| candidate.as_str().eq_ignore_ascii_case(value))
        .map(Some)
}

fn parse_accessory_option(
    value: Option<&str>,
    default: Option<AvatarAccessory>,
) -> Result<Option<AvatarAccessory>, String> {
    match value.map(str::trim) {
        Some(raw) if !raw.is_empty() => {
            parse_accessory_name(raw).ok_or_else(|| INVALID_AVATAR_ACCESSORY_MESSAGE.to_string())
        }
        _ => Ok(default),
    }
}

fn accessory_name(accessory: Option<AvatarAccessory>) -> &'static str {
    accessory.map_or("none", AvatarAccessory::as_str)
}

fn accessory_catalog_names() -> Vec<&'static str> {
    std::iter::once("none")
        .chain(
            AvatarAccessory::ALL
                .iter()
                .copied()
                .map(AvatarAccessory::as_str),
        )
        .collect()
}

fn is_valid_namespace_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NAMESPACE_COMPONENT_BYTES
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn apply_no_store(headers: &mut HeaderMap) {
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
}

fn no_store(response: impl IntoResponse) -> Response {
    let mut response = response.into_response();
    apply_no_store(response.headers_mut());
    response
}

fn bad_request(message: &str) -> Response {
    no_store((StatusCode::BAD_REQUEST, message.to_string()))
}

fn internal_error(error: impl std::fmt::Display) -> Response {
    tracing::error!(error = %error, "avatar generation failed");
    no_store((StatusCode::INTERNAL_SERVER_ERROR, INTERNAL_ERROR_MESSAGE))
}

fn request_timeout(message: &str) -> Response {
    no_store((StatusCode::REQUEST_TIMEOUT, message.to_string()))
}

fn server_busy() -> Response {
    no_store((
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::RETRY_AFTER, "1")],
        "server busy, retry shortly",
    ))
}

fn draw_rect(image: &mut RgbaImage, x: u32, y: u32, width: u32, height: u32, color: Rgba<u8>) {
    let end_y = y.saturating_add(height).min(image.height());
    let end_x = x.saturating_add(width).min(image.width());
    for yy in y..end_y {
        for xx in x..end_x {
            image.put_pixel(xx, yy, color);
        }
    }
}

fn draw_circle(image: &mut RgbaImage, cx: i32, cy: i32, radius: i32, color: Rgba<u8>) {
    if radius < 0 {
        return;
    }
    for y in -radius..=radius {
        for x in -radius..=radius {
            if is_inside_circle(x, y, radius) {
                let Some(px) = cx.checked_add(x) else {
                    continue;
                };
                let Some(py) = cy.checked_add(y) else {
                    continue;
                };
                if px >= 0 && py >= 0 && (px as u32) < image.width() && (py as u32) < image.height()
                {
                    image.put_pixel(px as u32, py as u32, color);
                }
            }
        }
    }
}

fn is_inside_circle(x: i32, y: i32, radius: i32) -> bool {
    if radius < 0 {
        return false;
    }
    let x_squared = i64::from(x) * i64::from(x);
    let y_squared = i64::from(y) * i64::from(y);
    let radius_squared = i64::from(radius) * i64::from(radius);
    x_squared + y_squared <= radius_squared
}

fn overlay(
    canvas: &mut RgbaImage,
    image: &RgbaImage,
    x: u32,
    y: u32,
) -> Result<(), image::ImageError> {
    canvas.copy_from(image, x, y)
}

fn shared_page_styles() -> &'static str {
    r#"
    :root {
      --bg: #fbf6ee;
      --panel: rgba(255,255,255,0.86);
      --ink: #1f2933;
      --muted: #52606d;
      --line: rgba(31, 41, 51, 0.08);
      --accent: #a64619;
      --accent-strong: #963c13;
      --surface: rgba(255,255,255,0.74);
      font-family: "IBM Plex Sans", "Segoe UI", sans-serif;
    }
    * { box-sizing: border-box; }
    [hidden] { display: none !important; }
    :focus-visible { outline: 3px solid #006c70; outline-offset: 3px; }
    body {
      margin: 0;
      min-height: 100vh;
      background:
        radial-gradient(circle at top left, rgba(255, 214, 170, 0.95), transparent 26%),
        radial-gradient(circle at bottom right, rgba(217, 122, 66, 0.18), transparent 30%),
        linear-gradient(135deg, #fbf6ee, #f2ece4);
      color: var(--ink);
      padding: 20px;
    }
    main {
      width: min(1180px, 100%);
      margin: 0 auto;
      background: var(--panel);
      border: 1px solid var(--line);
      border-radius: 16px;
      box-shadow: 0 12px 40px rgba(75, 48, 25, 0.09);
      overflow: clip;
      overflow-wrap: anywhere;
    }
    .site-nav {
      display: flex;
      justify-content: space-between;
      align-items: center;
      gap: 16px;
      padding: 20px 28px;
      border-bottom: 1px solid var(--line);
      background: rgba(255,255,255,0.5);
    }
    .brand {
      font-weight: 800;
      letter-spacing: 0;
      color: var(--ink);
      text-decoration: none;
    }
    .nav-links, .footer-links {
      display: flex;
      flex-wrap: wrap;
      gap: 8px 16px;
      align-items: center;
    }
    .nav-links a, .footer-links a, .language-switcher summary {
      display: inline-block;
      line-height: 1.5;
    }
    .footer-links {
      width: fit-content;
      max-width: 100%;
    }
    .nav-links a, .footer-links a, .inline-link, .language-switcher summary {
      color: var(--accent-strong);
      text-decoration: none;
      font-weight: 700;
    }
    .nav-links a:hover, .footer-links a:hover, .inline-link:hover, .language-switcher summary:hover {
      text-decoration: underline;
    }
    .language-switcher {
      position: relative;
      margin-inline-start: auto;
    }
    .language-switcher summary {
      cursor: pointer;
      list-style: none;
    }
    .language-switcher summary::-webkit-details-marker {
      display: none;
    }
    .language-switcher summary span::after {
      content: " ▾";
      font-size: 0.82em;
    }
    .language-menu {
      position: absolute;
      inset-inline-end: 0;
      bottom: calc(100% + 8px);
      width: min(320px, calc(100vw - 60px));
      padding: 10px;
      background: white;
      border: 1px solid var(--line);
      border-radius: 14px;
      box-shadow: 0 18px 40px rgba(82,96,109,0.16);
      display: grid;
      gap: 8px;
      z-index: 10;
    }
    .language-search {
      width: 100%;
      border: 1px solid rgba(82, 96, 109, 0.18);
      background: rgba(255,255,255,0.96);
      color: var(--ink);
      border-radius: 10px;
      padding: 10px 12px;
      font: inherit;
      outline: none;
    }
    .language-search:focus {
      border-color: rgba(217, 122, 66, 0.65);
      box-shadow: 0 0 0 4px rgba(217, 122, 66, 0.12);
    }
    .language-list {
      display: grid;
      gap: 4px;
      max-height: min(260px, 42vh);
      overflow-y: auto;
      overscroll-behavior: contain;
      padding-inline-end: 4px;
      scrollbar-width: thin;
    }
    .language-menu a {
      padding: 8px 10px;
      border-radius: 10px;
      color: var(--ink);
      text-decoration: none;
      overflow-wrap: anywhere;
    }
    .language-menu a:hover, .language-menu a[aria-current="true"] {
      background: rgba(217, 122, 66, 0.12);
      color: var(--accent-strong);
      text-decoration: none;
    }
    .language-empty {
      color: var(--muted);
      padding: 8px 10px;
      font-size: 0.94rem;
    }
    .page {
      padding: 36px;
      display: grid;
      grid-template-columns: minmax(0, 1fr);
      gap: 18px;
    }
    .eyebrow {
      text-transform: uppercase;
      color: var(--accent);
      font-weight: 700;
      font-size: 0.8rem;
      letter-spacing: 0;
    }
    h1 {
      font-size: 2.25rem;
      line-height: 1.15;
      margin: 8px 0 8px;
      letter-spacing: 0;
      text-wrap: balance;
    }
    h2 {
      margin: 12px 0 8px;
      font-size: 1.2rem;
    }
    p, li {
      color: var(--muted);
      line-height: 1.7;
      font-size: 1rem;
    }
    ul {
      margin: 0;
      padding-inline-start: 20px;
    }
    .lead {
      max-width: 70ch;
      margin: 0;
    }
    .content-grid {
      display: grid;
      gap: 18px 32px;
      grid-template-columns: repeat(auto-fit, minmax(min(390px, 100%), 1fr));
    }
    .card {
      min-width: 0;
      grid-template-columns: minmax(0, 1fr);
      padding-block: 20px 4px;
      border-block-start: 1px solid var(--line);
      display: grid;
      align-content: start;
      gap: 10px;
    }
    .card h2, .card p { margin: 0; }
    pre {
      white-space: pre-wrap;
      overflow-wrap: anywhere;
      margin: 0;
      padding: 14px;
      background: #f3f7f7;
      border: 1px solid var(--line);
      border-radius: 6px;
      overflow: auto;
      font-size: 0.94rem;
      line-height: 1.5;
    }
    code {
      font-family: "IBM Plex Mono", monospace;
    }
    pre, code, .url-text {
      direction: ltr;
      text-align: left;
      unicode-bidi: plaintext;
    }
    .site-footer {
      padding: 24px 28px 28px;
      border-top: 1px solid var(--line);
      display: grid;
      grid-template-columns: minmax(0, 1fr);
      gap: 10px;
      background: rgba(255,255,255,0.52);
    }
    .footer-copy {
      color: var(--muted);
      font-size: 0.95rem;
    }
    @media (max-width: 860px) {
      body { padding: 0; }
      main { border: 0; border-radius: 0; }
      .site-nav {
        align-items: start;
        flex-direction: column;
        gap: 8px;
        padding: 14px 18px;
      }
      .page, .site-footer { padding: 18px; }
      .nav-links, .footer-links { gap: 4px 14px; font-size: 0.94rem; }
      .language-menu { width: min(320px, calc(100vw - 36px)); }
      h1 { font-size: 1.75rem; }
    }
    "#
}

fn render_footer_html(i18n: I18n, path: &str) -> String {
    format!(
        r#"<footer class="site-footer">
  <div class="footer-links">
    <a href="{help_href}">{help}</a>
    <a href="{docs_href}">{docs}</a>
    <a href="{terms_href}">{terms}</a>
    <a href="{privacy_href}">{privacy}</a>
    <a href="{repo}" target="_blank" rel="noreferrer">{repository}</a>
    <a href="{crate_url}" target="_blank" rel="noreferrer">{rust_crate}</a>
    {language_switcher}
  </div>
  <div class="footer-copy">
    {copy}
  </div>
</footer>"#,
        help_href = localized_path(i18n.locale, "help"),
        docs_href = localized_path(i18n.locale, "docs"),
        terms_href = localized_path(i18n.locale, "terms"),
        privacy_href = localized_path(i18n.locale, "privacy"),
        help = i18n.t_attr("nav.help", "Help"),
        docs = i18n.t_attr("nav.docs", "Docs"),
        terms = i18n.t_attr("nav.terms", "Terms"),
        privacy = i18n.t_attr("nav.privacy", "Privacy"),
        repository = i18n.t_attr("nav.repository", "Repository"),
        rust_crate = i18n.t_attr("nav.rust_crate", "Rust Crate"),
        language_switcher = render_language_switcher(i18n, path),
        copy = i18n.t_attr("footer.copy", "hashavatar.app is a deterministic avatar API and demo service built on the open-source hashavatar Rust crate."),
        repo = REPOSITORY_URL,
        crate_url = CRATE_URL,
    )
}

fn render_language_switcher(i18n: I18n, path: &str) -> String {
    let active = i18n.locale;
    let active_label = format!("{} {}", active.flag, active.display_name);
    let links = locales()
        .iter()
        .map(|locale| {
            let label = escape_html_attribute(&format!("{} {}", locale.flag, locale.display_name));
            let href = escape_html_attribute(&localized_path(locale, path));
            let current = if locale.locale_id == active.locale_id {
                r#" aria-current="true""#
            } else {
                ""
            };
            let lang = escape_html_attribute(&locale.html_lang);
            format!(r#"<a href="{href}" lang="{lang}" dir="auto"{current}>{label}</a>"#)
        })
        .collect::<Vec<_>>()
        .join("");

    format!(
        r#"<details class="language-switcher">
      <summary aria-label="{label}: {active}"><span>{active}</span></summary>
      <div class="language-menu">
        <input class="language-search" type="search" aria-label="{search_label}" placeholder="{search_placeholder}" autocomplete="off" spellcheck="false" />
        <div class="language-list">{links}</div>
        <div class="language-empty" role="status" hidden>{no_results}</div>
      </div>
    </details>"#,
        label = i18n.t_attr("language.selector_label", "Language"),
        search_label = i18n.t_attr("language.search_label", "Search language"),
        search_placeholder = i18n.t_attr("language.search_placeholder", "Search language"),
        no_results = i18n.t_attr("language.no_results", "No languages found"),
        active = escape_html_attribute(&active_label),
        links = links,
    )
}

fn render_language_switcher_script(csp_nonce: &CspNonce) -> String {
    format!(
        r#"<script nonce="{}">{}</script>"#,
        escape_html_attribute(csp_nonce.as_str()),
        include_str!("language.js"),
    )
}

fn escape_html_attribute(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn selected_attr(selected: bool) -> &'static str {
    if selected { " selected" } else { "" }
}

fn avatar_kind_label(kind: AvatarKind) -> &'static str {
    match kind {
        AvatarKind::Cat => "Cat",
        AvatarKind::Dog => "Dog",
        AvatarKind::Robot => "Robot",
        AvatarKind::Fox => "Fox",
        AvatarKind::Alien => "Alien",
        AvatarKind::Monster => "Monster",
        AvatarKind::Ghost => "Ghost",
        AvatarKind::Slime => "Slime",
        AvatarKind::Bird => "Bird",
        AvatarKind::Wizard => "Wizard",
        AvatarKind::Skull => "Skull",
        AvatarKind::Paws => "Paws",
        AvatarKind::Planet => "Planet",
        AvatarKind::Rocket => "Rocket",
        AvatarKind::Mushroom => "Mushroom",
        AvatarKind::Cactus => "Cactus",
        AvatarKind::Frog => "Frog",
        AvatarKind::Panda => "Panda",
        AvatarKind::Cupcake => "Cupcake",
        AvatarKind::Pizza => "Pizza",
        AvatarKind::Icecream => "Ice Cream",
        AvatarKind::Octopus => "Octopus",
        AvatarKind::Knight => "Knight",
        AvatarKind::Bear => "Bear",
        AvatarKind::Penguin => "Penguin",
        AvatarKind::Dragon => "Dragon",
        AvatarKind::Ninja => "Ninja",
        AvatarKind::Astronaut => "Astronaut",
        AvatarKind::Diamond => "Diamond",
        AvatarKind::CoffeeCup => "Coffee Cup",
        AvatarKind::Shield => "Shield",
    }
}

fn background_label(background: AvatarBackground) -> &'static str {
    match background {
        AvatarBackground::Themed => "Themed",
        AvatarBackground::White => "White",
        AvatarBackground::Black => "Black",
        AvatarBackground::Dark => "Dark",
        AvatarBackground::Light => "Light",
        AvatarBackground::Transparent => "Transparent",
        AvatarBackground::PolkaDot => "Polka Dot",
        AvatarBackground::Striped => "Striped",
        AvatarBackground::Checkerboard => "Checkerboard",
        AvatarBackground::Grid => "Grid",
        AvatarBackground::Sunrise => "Sunrise",
        AvatarBackground::Ocean => "Ocean",
        AvatarBackground::Starry => "Starry",
    }
}

fn accessory_label(accessory: Option<AvatarAccessory>) -> &'static str {
    match accessory {
        None => "None",
        Some(AvatarAccessory::Glasses) => "Glasses",
        Some(AvatarAccessory::Hat) => "Hat",
        Some(AvatarAccessory::Headphones) => "Headphones",
        Some(AvatarAccessory::Crown) => "Crown",
        Some(AvatarAccessory::Bowtie) => "Bowtie",
        Some(AvatarAccessory::Eyepatch) => "Eyepatch",
        Some(AvatarAccessory::Scarf) => "Scarf",
        Some(AvatarAccessory::Halo) => "Halo",
        Some(AvatarAccessory::Horns) => "Horns",
    }
}

fn color_label(color: AvatarColor) -> &'static str {
    match color {
        AvatarColor::Default => "Default",
        AvatarColor::NeonMint => "Neon Mint",
        AvatarColor::PastelPink => "Pastel Pink",
        AvatarColor::Crimson => "Crimson",
        AvatarColor::Gold => "Gold",
        AvatarColor::DeepSeaBlue => "Deep Sea Blue",
    }
}

fn expression_label(expression: AvatarExpression) -> &'static str {
    match expression {
        AvatarExpression::Default => "Default",
        AvatarExpression::Happy => "Happy",
        AvatarExpression::Grumpy => "Grumpy",
        AvatarExpression::Surprised => "Surprised",
        AvatarExpression::Sleepy => "Sleepy",
        AvatarExpression::Winking => "Winking",
        AvatarExpression::Cool => "Cool",
        AvatarExpression::Crying => "Crying",
    }
}

fn shape_label(shape: AvatarShape) -> &'static str {
    match shape {
        AvatarShape::Square => "Square",
        AvatarShape::Circle => "Circle",
        AvatarShape::Squircle => "Squircle",
        AvatarShape::Hexagon => "Hexagon",
        AvatarShape::Octagon => "Octagon",
    }
}

fn kind_options_html(selected: AvatarKind) -> String {
    AvatarKind::ALL
        .iter()
        .copied()
        .map(|kind| {
            format!(
                r#"<option value="{value}" data-identity="{value}@hashavatar.app" data-supports-layers="{supports_layers}"{selected}>{label}</option>"#,
                value = kind.as_str(),
                label = avatar_kind_label(kind),
                supports_layers = kind.capabilities().has_face_anchors(),
                selected = selected_attr(kind == selected),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn background_options_html(selected: AvatarBackground) -> String {
    AvatarBackground::ALL
        .iter()
        .copied()
        .map(|background| {
            format!(
                r#"<option value="{value}"{selected}>{label}</option>"#,
                value = background.as_str(),
                label = background_label(background),
                selected = selected_attr(background == selected),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn accessory_options_html(selected: Option<AvatarAccessory>) -> String {
    std::iter::once(None)
        .chain(AvatarAccessory::ALL.iter().copied().map(Some))
        .map(|accessory| {
            format!(
                r#"<option value="{value}"{selected}>{label}</option>"#,
                value = accessory_name(accessory),
                label = accessory_label(accessory),
                selected = selected_attr(accessory == selected),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn color_options_html(selected: AvatarColor) -> String {
    AvatarColor::ALL
        .iter()
        .copied()
        .map(|color| {
            format!(
                r#"<option value="{value}"{selected}>{label}</option>"#,
                value = color.as_str(),
                label = color_label(color),
                selected = selected_attr(color == selected),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn expression_options_html(selected: AvatarExpression) -> String {
    AvatarExpression::ALL
        .iter()
        .copied()
        .map(|expression| {
            format!(
                r#"<option value="{value}"{selected}>{label}</option>"#,
                value = expression.as_str(),
                label = expression_label(expression),
                selected = selected_attr(expression == selected),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn shape_options_html(selected: AvatarShape) -> String {
    AvatarShape::ALL
        .iter()
        .copied()
        .map(|shape| {
            format!(
                r#"<option value="{value}"{selected}>{label}</option>"#,
                value = shape.as_str(),
                label = shape_label(shape),
                selected = selected_attr(shape == selected),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn render_nav_html(i18n: I18n) -> String {
    format!(
        r#"<nav class="site-nav">
      <a class="brand" href="{home_href}">{site_name}</a>
      <div class="nav-links">
        <a href="{help_href}">{help}</a>
        <a href="{docs_href}">{docs}</a>
        <a href="{terms_href}">{terms}</a>
        <a href="{privacy_href}">{privacy}</a>
        <a href="{repo}" target="_blank" rel="noreferrer">{repository}</a>
        <a href="{crate_url}" target="_blank" rel="noreferrer">{rust_crate}</a>
      </div>
    </nav>"#,
        home_href = localized_path(i18n.locale, ""),
        help_href = localized_path(i18n.locale, "help"),
        docs_href = localized_path(i18n.locale, "docs"),
        terms_href = localized_path(i18n.locale, "terms"),
        privacy_href = localized_path(i18n.locale, "privacy"),
        help = i18n.t_attr("nav.help", "Help"),
        docs = i18n.t_attr("nav.docs", "Docs"),
        terms = i18n.t_attr("nav.terms", "Terms"),
        privacy = i18n.t_attr("nav.privacy", "Privacy"),
        repository = i18n.t_attr("nav.repository", "Repository"),
        rust_crate = i18n.t_attr("nav.rust_crate", "Rust Crate"),
        repo = REPOSITORY_URL,
        crate_url = CRATE_URL,
        site_name = SITE_NAME,
    )
}

fn canonical_redirect(uri: &Uri, canonical: &str) -> Option<Response> {
    // Compare the wire representation, not decoded values. Only the canonical
    // image should occupy a shared cache entry, never each spelling of its URL.
    let incoming = uri.path_and_query().map(|value| value.as_str());
    (incoming != Some(canonical)).then(|| no_store(Redirect::permanent(canonical)))
}

fn image_url(
    path: &str,
    identity: &str,
    tenant: &str,
    style_version: &str,
    options: &[(&str, &str)],
) -> String {
    // Match URLSearchParams in the generator, including the optional namespace.
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("id", identity.trim())
        .append_pair("tenant", tenant)
        .extend_pairs(options);
    if style_version != DEFAULT_NAMESPACE_STYLE {
        query.append_pair("style_version", style_version);
    }
    format!("{path}?{}", query.finish())
}

fn og_image_url(identity: &str, tenant: &str, style_version: &str, kind: AvatarKind) -> String {
    image_url(
        "/og.png",
        identity,
        tenant,
        style_version,
        &[("kind", kind.as_str())],
    )
}

fn default_avatar_url() -> String {
    AvatarRequest::default().canonical_url()
}

fn render_meta_tags(
    title: &str,
    description: &str,
    path: &str,
    csp_nonce: &CspNonce,
    i18n: I18n,
) -> String {
    let canonical = format!("{SITE_URL}{}", localized_path(i18n.locale, path));
    let preview_image = format!(
        "{SITE_URL}{}",
        og_image_url(
            SITE_NAME,
            DEFAULT_NAMESPACE_TENANT,
            DEFAULT_NAMESPACE_STYLE,
            AvatarKind::Monster
        )
    );
    let full_title = format!("{title} · {SITE_NAME}");

    format!(
        r#"<title>{title}</title>
  <meta name="description" content="{description}" />
  <meta name="robots" content="index,follow,max-image-preview:large,max-snippet:-1,max-video-preview:-1" />
  <link rel="canonical" href="{canonical}" />
  <link rel="icon" href="/favicon.svg" type="image/svg+xml" />
  <link rel="manifest" href="/site.webmanifest" />
  <meta property="og:type" content="website" />
  <meta property="og:site_name" content="{site_name}" />
  <meta property="og:title" content="{title}" />
  <meta property="og:description" content="{description}" />
  <meta property="og:url" content="{canonical}" />
  <meta property="og:image" content="{image}" />
  <meta property="og:image:alt" content="Procedural avatar preview from hashavatar.app" />
  <meta name="twitter:card" content="summary_large_image" />
  <meta name="twitter:title" content="{title}" />
  <meta name="twitter:description" content="{description}" />
  <meta name="twitter:image" content="{image}" />
  {json_ld}"#,
        title = escape_html_attribute(&full_title),
        description = escape_html_attribute(description),
        canonical = escape_html_attribute(&canonical),
        image = escape_html_attribute(&preview_image),
        site_name = escape_html_attribute(SITE_NAME),
        json_ld = render_json_ld(&full_title, description, &canonical, csp_nonce),
    )
}

fn json_script_string(value: &str, fallback: &str) -> String {
    let json = serde_json::to_string(value)
        .or_else(|_| serde_json::to_string(fallback))
        .unwrap_or_else(|_| "\"\"".to_string());
    escape_json_script_payload(json)
}

fn escape_json_script_payload(json: String) -> String {
    json.replace("</", "<\\/")
        .replace("<!--", "<\\u0021--")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn render_json_ld(title: &str, description: &str, canonical: &str, csp_nonce: &CspNonce) -> String {
    let title = json_script_string(title, "hashavatar.app");
    let description = json_script_string(description, "Deterministic avatar API");
    let canonical = json_script_string(canonical, &format!("{SITE_URL}/"));
    let site_url = json_script_string(SITE_URL, SITE_URL);
    let search_target = json_script_string(
        &format!("{SITE_URL}/?id={{search_term_string}}"),
        &format!("{SITE_URL}/?id={{search_term_string}}"),
    );
    let nonce = escape_html_attribute(csp_nonce.as_str());

    format!(
        r#"<script nonce="{nonce}" type="application/ld+json">{{
  "@context": "https://schema.org",
  "@type": "WebSite",
  "name": {title},
  "url": {site_url},
  "description": {description},
  "potentialAction": {{
    "@type": "SearchAction",
    "target": {search_target},
    "query-input": "required name=search_term_string"
  }}
}}</script>
<script nonce="{nonce}" type="application/ld+json">{{
  "@context": "https://schema.org",
  "@type": "WebPage",
  "name": {title},
  "url": {canonical},
  "description": {description},
  "isPartOf": {{
    "@type": "WebSite",
    "name": "hashavatar.app",
    "url": {site_url}
  }}
}}</script>"#,
        title = title,
        description = description,
        canonical = canonical,
        site_url = site_url,
        search_target = search_target,
        nonce = nonce,
    )
}

fn render_telemetry_script(csp_nonce: &CspNonce, route: &str, section: &str, i18n: I18n) -> String {
    let nonce = escape_html_attribute(csp_nonce.as_str());
    let route = json_script_string(route, "/");
    let section = json_script_string(section, "home");
    let locale = json_script_string(i18n.locale_id(), DEFAULT_LOCALE_ID);
    let repository_url = json_script_string(REPOSITORY_URL, REPOSITORY_URL);
    let crate_url = json_script_string(CRATE_URL, CRATE_URL);

    format!(
        r#"<script nonce="{nonce}">
    (function () {{
      const pageRoute = {route};
      const pageSection = {section};
      const pageLocale = {locale};
      const repositoryUrl = {repository_url};
      const crateUrl = {crate_url};
      let visibleStartedAt = Date.now();
      let visibleMillis = 0;

      function sendJson(endpoint, payload) {{
        try {{
          const body = JSON.stringify(payload);
          if (navigator.sendBeacon) {{
            const blob = new Blob([body], {{ type: "application/json" }});
            if (navigator.sendBeacon(endpoint, blob)) {{
              return;
            }}
          }}
          fetch(endpoint, {{
            method: "POST",
            headers: {{ "content-type": "application/json" }},
            body,
            credentials: "same-origin",
            keepalive: true,
          }}).catch(() => {{}});
        }} catch (_) {{}}
      }}

      function flushVisibleTime() {{
        const activeMillis = document.visibilityState === "visible"
          ? Math.max(0, Date.now() - visibleStartedAt)
          : 0;
        const seconds = Math.min(86400, Math.round((visibleMillis + activeMillis) / 1000));
        if (seconds > 0) {{
          sendJson("/telemetry/page-visible", {{
            route: pageRoute,
            section: pageSection,
            locale: pageLocale,
            seconds,
          }});
        }}
        visibleMillis = 0;
        visibleStartedAt = Date.now();
      }}

      document.addEventListener("visibilitychange", () => {{
        if (document.visibilityState === "hidden") {{
          visibleMillis += Math.max(0, Date.now() - visibleStartedAt);
          flushVisibleTime();
        }} else {{
          visibleStartedAt = Date.now();
        }}
      }});
      window.addEventListener("pagehide", flushVisibleTime);

      document.addEventListener("click", (event) => {{
        const link = event.target.closest && event.target.closest("a[href]");
        if (!link) {{
          return;
        }}
        const href = link.href || "";
        if (href.startsWith(repositoryUrl)) {{
          sendJson("/telemetry/click", {{ kind: "github", target: "repository", locale: pageLocale }});
        }} else if (href.startsWith(crateUrl)) {{
          sendJson("/telemetry/click", {{ kind: "outbound", target: "crate", locale: pageLocale }});
        }}
      }});

      window.hashavatarTelemetry = {{
        click(kind, target) {{
          sendJson("/telemetry/click", {{ kind, target, locale: pageLocale }});
        }},
        avatar(payload) {{
          sendJson("/telemetry/avatar-generate", Object.assign({{ locale: pageLocale }}, payload));
        }},
      }};
    }})();
  </script>"#,
        nonce = nonce,
        route = route,
        section = section,
        locale = locale,
        repository_url = repository_url,
        crate_url = crate_url,
    )
}

struct PageHtmlParams<'a> {
    page_title: String,
    description: String,
    path: &'a str,
    eyebrow: String,
    lead: String,
    body: String,
    csp_nonce: &'a CspNonce,
    telemetry_enabled: bool,
    i18n: I18n,
}

fn render_page_html(params: PageHtmlParams<'_>) -> String {
    let PageHtmlParams {
        page_title,
        description,
        path,
        eyebrow,
        lead,
        body,
        csp_nonce,
        telemetry_enabled,
        i18n,
    } = params;
    let nonce = escape_html_attribute(csp_nonce.as_str());
    let telemetry_script = if telemetry_enabled {
        render_telemetry_script(csp_nonce, path, section_for_path(path), i18n)
    } else {
        String::new()
    };
    format!(
        r#"<!DOCTYPE html>
<html lang="{html_lang}" dir="{dir}">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  {meta_tags}
  <style nonce="{nonce}">{styles}</style>
</head>
<body>
  <main>
    {nav}
    <section class="page">
      <div class="eyebrow">{eyebrow}</div>
      <h1>{page_title}</h1>
      <p class="lead">{lead}</p>
      {body}
    </section>
    {footer}
  </main>
  {language_switcher_script}
  {telemetry_script}
</body>
</html>"#,
        meta_tags = render_meta_tags(&page_title, &description, path, csp_nonce, i18n),
        styles = shared_page_styles(),
        nonce = nonce,
        html_lang = escape_html_attribute(i18n.html_lang()),
        dir = escape_html_attribute(i18n.dir()),
        nav = render_nav_html(i18n),
        eyebrow = escape_html_attribute(&eyebrow),
        page_title = escape_html_attribute(&page_title),
        lead = escape_html_attribute(&lead),
        body = body,
        footer = render_footer_html(i18n, path),
        language_switcher_script = render_language_switcher_script(csp_nonce),
        telemetry_script = telemetry_script,
    )
}

fn render_index_html(csp_nonce: &CspNonce, telemetry_enabled: bool, i18n: I18n) -> String {
    let description = i18n.t("hero.description", "Choose a style, then copy the public link or download your WebP image. The same ID and settings give you the same avatar.");
    let nonce = escape_html_attribute(csp_nonce.as_str());
    let telemetry_script = if telemetry_enabled {
        render_telemetry_script(csp_nonce, "/", "home", i18n)
    } else {
        String::new()
    };
    format!(
        r#"<!DOCTYPE html>
<html lang="{html_lang}" dir="{dir}">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  {meta_tags}
  <style nonce="{nonce}">
    {styles}
    {demo_styles}
  </style>
</head>
<body>
  <main>
    {nav}
    <div id="rate-limit-notice" hidden data-request-limit="{avatar_limit}" data-window-seconds="{window_seconds}">
      <span role="alert">{rate_limit_notice}</span>
      <span id="retry-countdown" role="timer" dir="ltr"></span>
    </div>
    <section class="hero">
      <div class="copy">
        <div class="intro">
          <h1>{hero_title}</h1>
          <p>{hero_description}</p>
        </div>
        <div class="generator" data-copied="{copied}" data-copy-failed="{copy_failed}" data-namespace-limit="{MAX_NAMESPACE_COMPONENT_BYTES}">
          <div class="field-grid full">
            <div>
              <label for="identity">{identity_label}</label>
              <input id="identity" type="text" value="{id}" placeholder="{id}" data-max-bytes="{MAX_ID_BYTES}" aria-describedby="identity-error privacy-tip" dir="auto" spellcheck="false" autocapitalize="off" autocomplete="off" />
              <small id="identity-error" class="field-error" role="alert" hidden>UTF-8: &le; {MAX_ID_BYTES} B</small>
              <p id="privacy-tip">{hero_privacy_tip}</p>
            </div>
          </div>

          <div class="field-grid">
            <div>
              <label for="tenant">{tenant_label}</label>
              <input id="tenant" type="text" value="{tenant}" placeholder="{tenant}" aria-describedby="tenant-error" dir="ltr" spellcheck="false" autocapitalize="off" autocomplete="off" />
              <small id="tenant-error" class="field-error" role="alert" dir="ltr" hidden>1&ndash;{MAX_NAMESPACE_COMPONENT_BYTES}: A&ndash;Z a&ndash;z 0&ndash;9 _ -</small>
            </div>
            <div>
              <label for="style-version">{style_version_label}</label>
              <input id="style-version" type="text" placeholder="{style_placeholder}" aria-describedby="style-version-error" dir="ltr" spellcheck="false" autocapitalize="off" autocomplete="off" />
              <small id="style-version-error" class="field-error" role="alert" dir="ltr" hidden>1&ndash;{MAX_NAMESPACE_COMPONENT_BYTES}: A&ndash;Z a&ndash;z 0&ndash;9 _ -</small>
            </div>
          </div>

          <div class="field-grid">
            <div>
              <label for="kind">{avatar_type_label}</label>
              <select id="kind">
                {kind_options}
              </select>
            </div>
            <div>
              <label for="background">{background_label}</label>
              <select id="background">
                {background_options}
              </select>
            </div>
          </div>

          <div class="field-grid">
            <div>
              <label for="accessory">{accessory_label}</label>
              <select id="accessory">
                {accessory_options}
              </select>
            </div>
            <div>
              <label for="color">{color_label}</label>
              <select id="color">
                {color_options}
              </select>
            </div>
          </div>

          <div class="field-grid">
            <div>
              <label for="expression">{expression_label}</label>
              <select id="expression">
                {expression_options}
              </select>
            </div>
            <div>
              <label for="shape">{shape_label}</label>
              <select id="shape">
                {shape_options}
              </select>
            </div>
          </div>

          <div class="field-grid full">
            <div>
              <label for="size">{size_label}</label>
              <select id="size">
                <option value="128">128</option>
                <option value="{DEFAULT_SIZE}" selected>{DEFAULT_SIZE}</option>
                <option value="320">320</option>
                <option value="512">512</option>
                <option value="{MAX_SIZE}">{MAX_SIZE}</option>
              </select>
            </div>
          </div>

          <div class="actions">
            <button id="copy-button" type="button">{copy_url_label}</button>
            <a id="download-button" class="button-link" href="{default_url}" download="hashavatar.webp">{download_label}</a>
            <a id="open-button" class="button-link secondary" href="{default_url}" target="_blank" rel="noreferrer">{open_raw_label}</a>
          </div>
          <div id="copy-status" role="status"></div>
        </div>
        <div class="outputs">
          <div class="url-panel">
            <div class="url-label">{direct_url_label}</div>
            <div id="avatar-url" class="url-text"></div>
          </div>

          <div class="url-panel">
            <div class="url-label">{machine_api_label}</div>
            <div class="url-text"><a class="inline-link" href="/docs/openapi.json">/docs/openapi.json</a></div>
          </div>
        </div>
      </div>

      <div class="preview">
        <div class="panel">
          <noscript><img src="{default_url}" width="256" height="256" alt="Cat" /></noscript>
          <img id="avatar-preview" width="256" height="256" alt="Cat" hidden />
          <button type="button" class="secondary" id="retry-preview" hidden>&#x21bb; {retry_label}</button>
        </div>

        <div class="examples">
          <div class="example-header">
            <div class="url-label">{preset_examples_label}</div>
            <div class="example-controls">
              <button id="preset-prev" type="button" class="secondary" aria-label="Previous preset page">&larr;</button>
              <span id="example-page" class="example-page" dir="ltr" aria-live="polite"></span>
              <button id="preset-next" type="button" class="secondary" aria-label="Next preset page">&rarr;</button>
            </div>
          </div>
          <div class="example-grid" id="example-grid" data-page-size="{preset_page_size}" data-suffix="{preset_suffix}"></div>
        </div>
        <div class="preview-meta">
          <div><strong>{api_label}:</strong> <span id="api-mode" dir="ltr">{AVATAR_ENDPOINT}</span></div>
          <div><strong>{cache_label}:</strong> {cache_text}</div>
          <div><strong>{tip_label}:</strong> {tip_text}</div>
        </div>
      </div>
    </section>
    {footer}
  </main>
  {language_switcher_script}
  {telemetry_script}
  <script nonce="{nonce}">{demo_script}</script>
</body>
</html>"#,
        id = DEFAULT_ID,
        tenant = DEFAULT_NAMESPACE_TENANT,
        style_placeholder = i18n.t_attr("form.style_version_placeholder", "Default"),
        kind_options = kind_options_html(AvatarKind::Cat),
        background_options = background_options_html(AvatarBackground::Themed),
        accessory_options = accessory_options_html(DEFAULT_ACCESSORY),
        color_options = color_options_html(DEFAULT_COLOR),
        expression_options = expression_options_html(DEFAULT_EXPRESSION),
        shape_options = shape_options_html(DEFAULT_SHAPE),
        default_url = escape_html_attribute(&default_avatar_url()),
        demo_styles = include_str!("demo.css"),
        demo_script = include_str!("demo.js"),
        preset_page_size = PRESET_PAGE_SIZE,
        avatar_limit = RateLimitRoute::Avatar.limit(),
        window_seconds = RATE_LIMIT_WINDOW.as_secs(),
        rate_limit_notice = i18n.t_attr("preview.rate_limit", "Too many avatar requests. Previews will resume automatically."),
        meta_tags = render_meta_tags(
            &i18n.t("hero.title", "Hashavatar Demo Website"),
            &description,
            "/",
            csp_nonce,
            i18n,
        ),
        styles = shared_page_styles(),
        html_lang = escape_html_attribute(i18n.html_lang()),
        dir = escape_html_attribute(i18n.dir()),
        nav = render_nav_html(i18n),
        hero_title = i18n.t_attr("hero.title", "Generate A Public Avatar In Seconds"),
        hero_description = i18n.t_attr("hero.description", &description),
        hero_privacy_tip = i18n.t_attr("hero.privacy_tip", "Your ID is visible in the URL. Use a public identifier or a one-way hash instead of an email address."),
        identity_label = i18n.t_attr("form.identity", "Identity"),
        tenant_label = i18n.t_attr("form.namespace_tenant", "Namespace Tenant"),
        style_version_label = i18n.t_attr("form.style_version", "Style Version"),
        avatar_type_label = i18n.t_attr("form.avatar_type", "Avatar Type"),
        background_label = i18n.t_attr("form.background", "Background"),
        accessory_label = i18n.t_attr("form.accessory", "Accessory"),
        color_label = i18n.t_attr("form.accent_color", "Accent Color"),
        expression_label = i18n.t_attr("form.expression", "Expression"),
        shape_label = i18n.t_attr("form.shape", "Shape"),
        size_label = i18n.t_attr("form.size", "Size"),
        copy_url_label = i18n.t_attr("form.copy_url", "Copy URL"),
        download_label = i18n.t_attr("form.download", "Download"),
        open_raw_label = i18n.t_attr("form.open_raw", "Open Raw"),
        direct_url_label = i18n.t_attr("form.direct_url", "Direct URL"),
        machine_api_label = i18n.t_attr("form.machine_readable_api", "Machine-Readable API"),
        api_label = i18n.t_attr("preview.api", "API"),
        cache_label = i18n.t_attr("preview.cache", "Cache"),
        cache_text = i18n.t_attr("preview.cache_text", "Cloudflare-friendly long cache headers"),
        tip_label = i18n.t_attr("preview.tip", "Tip"),
        tip_text = i18n.t_attr("preview.tip_text", "Every URL is deterministic, so you can embed it directly in your app."),
        preset_examples_label = i18n.t_attr("preview.presets", "Preset Examples"),
        preset_suffix = i18n.t_attr("preview.preset_suffix", "preset"),
        retry_label = i18n.t_attr("preview.retry", "Retry"),
        copy_failed = i18n.t_attr("form.copy_failed", "Copy failed"),
        copied = i18n.t_attr("form.copied", "Copied"),
        nonce = nonce,
        footer = render_footer_html(i18n, ""),
        language_switcher_script = render_language_switcher_script(csp_nonce),
        telemetry_script = telemetry_script,
    )
}

fn help_choices_html() -> String {
    avatar_choices()
        .into_iter()
        .map(|choice| {
            let options = choice
                .values
                .into_iter()
                .map(|value| format!("<code>{}</code>", escape_html_attribute(value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("<li><code>{}</code>: {options}</li>", choice.name)
        })
        .collect()
}

fn render_help_html(csp_nonce: &CspNonce, telemetry_enabled: bool, i18n: I18n) -> String {
    let example = AvatarRequest {
        identity: "demo-42".into(),
        kind: AvatarKind::Robot,
        ..AvatarRequest::default()
    };
    let example_url = escape_html_attribute(&format!("{SITE_URL}{}", example.canonical_url()));
    render_page_html(PageHtmlParams {
        page_title: i18n.t("pages.help.title", "Help"),
        description: i18n.t(
            "pages.help.description",
            "Integration guide for using the hashavatar.app avatar API in web apps, frontends, and backends.",
        ),
        path: "/help",
        eyebrow: i18n.t("pages.help.eyebrow", "Integration Guide"),
        lead: i18n.t(
            "pages.help.lead",
            "Use hashavatar.app directly from the browser, your frontend, or your backend. Every avatar URL is deterministic, so the same identifier and options always produce the same result.",
        ),
        body: format!(
            r#"
<div class="content-grid">
  <section class="card">
    <h2>{basic_url}</h2>
    <p>{basic_url_text}</p>
    <pre><code>{example_url}</code></pre>
  </section>
  <section class="card">
    <h2>{path_style}</h2>
    <p>{path_style_text}</p>
    <pre><code>https://{site}/avatar/fox/fox%40hashavatar.app/webp</code></pre>
    <p dir="ltr"><code>308</code> &rarr; <code>{AVATAR_ENDPOINT}</code> · {DEFAULT_SIZE} px</p>
  </section>
  <section class="card">
    <h2>{html_example}</h2>
    <pre><code>&lt;img
  src="{embed_url}"
  alt="Generated robot avatar"
/&gt;</code></pre>
  </section>
  <section class="card">
    <h2>{javascript_example}</h2>
    <pre><code>const avatarUrl = new URL("https://{site}{AVATAR_ENDPOINT}");
avatarUrl.search = new URLSearchParams({{
  id: "demo-42",
  tenant: "{DEFAULT_NAMESPACE_TENANT}",
  algorithm: "{DEFAULT_HASH_ALGORITHM}",
  kind: "robot",
  background: "themed",
  accessory: "none",
  color: "default",
  expression: "default",
  shape: "square",
  format: "webp",
  size: "{DEFAULT_SIZE}",
}}).toString();</code></pre>
  </section>
</div>
<section class="card">
  <h2>{supported_parameters}</h2>
  <p>{privacy_tip}</p>
  <p>{namespace_text}</p>
  <ul dir="ltr">
    <li><code>id</code>: 1&ndash;{MAX_ID_BYTES} B (UTF-8)</li>
    <li><code>tenant</code>, <code>style_version</code>: 1&ndash;{MAX_NAMESPACE_COMPONENT_BYTES} (<code>A-Z a-z 0-9 _ -</code>)</li>
    {choices}
    <li><code>size</code>: {MIN_SIZE}&ndash;{MAX_SIZE} px</li>
  </ul>
  <p>{style_layer_note}</p>
</section>
<section class="card">
  <h2>{open_source}</h2>
  <p>{open_source_text} <a class="inline-link" href="{repo}" target="_blank" rel="noreferrer">{repository}</a> · <a class="inline-link" href="{crate_url}" target="_blank" rel="noreferrer">crates.io</a></p>
</section>
"#,
            site = SITE_NAME,
            repo = REPOSITORY_URL,
            crate_url = CRATE_URL,
            basic_url = i18n.t_attr("pages.help.basic_url", "Basic URL"),
            basic_url_text = i18n.t_attr("pages.help.basic_url_text", "Use the query endpoint when you want a simple public image URL."),
            path_style = i18n.t_attr("pages.help.path_style", "Path Style URL"),
            path_style_text = i18n.t_attr("pages.help.path_style_text", "Use the path form if you prefer cleaner embed URLs."),
            embed_url = escape_html_attribute(&example_url),
            html_example = i18n.t_attr("pages.help.html_example", "HTML Example"),
            javascript_example = i18n.t_attr("pages.help.javascript_example", "JavaScript Example"),
            choices = help_choices_html(),
            privacy_tip = i18n.t_attr("hero.privacy_tip", "Your ID is visible in the URL. Use a public identifier or a one-way hash instead of an email address."),
            namespace_text = i18n.t_attr("pages.docs.namespace_text", "Use tenant and style_version to keep visual identity spaces separate between products or rollout phases."),
            supported_parameters = i18n.t_attr("pages.help.supported_parameters", "Supported Parameters"),
            style_layer_note = i18n.t_attr("pages.help.style_layer_note", "Accessory and expression layers apply to character-style families."),
            open_source = i18n.t_attr("pages.help.open_source", "Open Source"),
            open_source_text = i18n.t_attr("pages.help.open_source_text", "The public site source lives in the GitHub repository and the reusable avatar renderer is published on crates.io."),
            repository = i18n.t_attr("nav.repository", "Repository"),
        ),
        csp_nonce,
        telemetry_enabled,
        i18n,
    })
}

fn render_docs_html(csp_nonce: &CspNonce, telemetry_enabled: bool, i18n: I18n) -> String {
    render_page_html(PageHtmlParams {
        page_title: i18n.t("pages.docs.title", "Docs"),
        description: i18n.t("pages.docs.lead", "Reference for public WebP avatar URLs and namespaces."),
        path: "/docs",
        eyebrow: format!("{} · {SITE_NAME} {}", i18n.t("pages.docs.eyebrow", "API Reference"), env!("CARGO_PKG_VERSION")),
        lead: i18n.t("pages.docs.lead", "This is the product-facing reference for the public API. The same identity, tenant, style version, avatar family, style options, size, and WebP output are intended to remain stable within a major release."),
        body: format!(
            r#"
<section class="card">
  <h2>{core_endpoints}</h2>
  <ul>
    <li><code>GET {AVATAR_ENDPOINT}</code>: {basic_url}</li>
    <li><code>GET /v1/avatar</code>: {basic_url}</li>
    <li><code>GET /avatar/&lt;kind&gt;/&lt;identity&gt;/webp</code>: {path_style}</li>
    <li><code>GET /docs/openapi.json</code>: {machine_api_label}</li>
  </ul>
  <p><strong>{cache_label}</strong>: {cache_text}</p>
  <p dir="ltr"><code>GET</code> / <code>HEAD</code> · <code>308 Permanent Redirect</code> &rarr; <code>Location: {AVATAR_ENDPOINT}?...</code></p>
  <p dir="ltr"><code>ETag</code> &rarr; <code>If-None-Match</code> &rarr; <code>304 Not Modified</code></p>
</section>
<section class="card">
  <h2>{operational_endpoints}</h2>
  <p>{operational_text}</p>
</section>
<div class="content-grid">
  <section class="card">
    <h2>{namespace_support}</h2>
    <p>{namespace_text}</p>
    <pre><code>GET {SITE_URL}{AVATAR_ENDPOINT}?id=demo-42&amp;tenant=acme&amp;algorithm=sha512&amp;kind=wizard&amp;background=white&amp;accessory=hat&amp;color=deep-sea-blue&amp;expression=cool&amp;shape=squircle&amp;format=webp&amp;size={DEFAULT_SIZE}&amp;style_version=brand-1</code></pre>
  </section>
  <section class="card">
    <h2>{anonymous_ids}</h2>
    <p>{anonymous_text}</p>
    <pre><code>printf '%s' 'user@example.com' | sha256sum | cut -d' ' -f1</code></pre>
  </section>
  <section class="card">
    <h2>{rate_limits}</h2>
    <p dir="ltr">WebP: {avatar_limit} / {window} s<br><code>/og.png</code>: {og_limit} / {window} s</p>
  </section>
  <section class="card">
    <h2>{timeouts}</h2>
    <p dir="ltr">WebP: {avatar_timeout} s<br><code>/og.png</code>: {og_timeout} s</p>
  </section>
</div>
<section class="card">
  <h2>{errors}</h2>
  <ul>
    <li><code>400</code>: {error_bad_request}</li>
    <li><code>408</code>: {timeouts}</li>
    <li><code>429</code>: {error_rate_limit} (<code>Retry-After</code>)</li>
    <li><code>500 Internal Server Error</code></li>
    <li><code>503 Service Unavailable</code></li>
  </ul>
</section>
<section class="card">
  <h2>{openapi}</h2>
  <p>{openapi_text} <a class="inline-link" href="/docs/openapi.json">/docs/openapi.json</a>.</p>
</section>
"#,
            basic_url = i18n.t_attr("pages.help.basic_url", "Basic URL"),
            path_style = i18n.t_attr("pages.help.path_style", "Path Style URL"),
            machine_api_label = i18n.t_attr("form.machine_readable_api", "Machine-Readable API"),
            core_endpoints = i18n.t_attr("pages.docs.core_endpoints", "Core Endpoints"),
            cache_label = i18n.t_attr("preview.cache", "Cache"),
            cache_text = i18n.t_attr("preview.cache_text", "public images can be cached by browsers and CDNs"),
            operational_endpoints = i18n.t_attr("pages.docs.operational_endpoints", "Operational Endpoints"),
            operational_text = i18n.t_attr("pages.docs.operational_text", "GET /healthz is public for load balancers and uptime checks. GET /metrics is loopback-only and returns 404 to non-local peers."),
            namespace_support = i18n.t_attr("pages.docs.namespace_support", "Namespace Support"),
            namespace_text = i18n.t_attr("pages.docs.namespace_text", "Use tenant and style_version to keep visual identity spaces separate between products or rollout phases."),
            anonymous_ids = i18n.t_attr("pages.docs.anonymous_ids", "Anonymous IDs"),
            anonymous_text = i18n.t_attr("pages.docs.anonymous_text", "Send an internal stable id or a one-way application hash instead of raw personal data."),
            rate_limits = i18n.t_attr("pages.docs.rate_limits", "Rate Limits"),
            avatar_limit = RateLimitRoute::Avatar.limit(),
            og_limit = RateLimitRoute::OgImage.limit(),
            window = RATE_LIMIT_WINDOW.as_secs(),
            timeouts = i18n.t_attr("pages.docs.timeouts", "Timeouts"),
            avatar_timeout = Duration::from_millis(AVATAR_TIMEOUT_MS).as_secs(),
            og_timeout = Duration::from_millis(OG_TIMEOUT_MS).as_secs(),
            errors = i18n.t_attr("pages.docs.errors", "Errors"),
            error_bad_request = i18n.t_attr("pages.docs.error_bad_request", "invalid kind, unsupported algorithm or format, size, or missing identity"),
            error_rate_limit = i18n.t_attr("pages.docs.error_rate_limit", "rate limit exceeded"),
            openapi = i18n.t_attr("pages.docs.openapi", "OpenAPI"),
            openapi_text = i18n.t_attr("pages.docs.openapi_text", "For generated clients or tooling, use"),
        ),
        csp_nonce,
        telemetry_enabled,
        i18n,
    })
}

fn render_terms_html(csp_nonce: &CspNonce, telemetry_enabled: bool, i18n: I18n) -> String {
    render_page_html(PageHtmlParams {
        page_title: i18n.t("pages.terms.title", "Terms"),
        description: i18n.t("pages.terms.description", "Best-effort service terms for the public hashavatar.app avatar API and demo website."),
        path: "/terms",
        eyebrow: i18n.t("pages.terms.eyebrow", "Service Terms"),
        lead: i18n.t("pages.terms.lead", "This public service is provided on an informational and best-effort basis. Use it only if that risk profile works for your application."),
        body: format!(r#"
<section class="card">
  <h2>{no_warranty}</h2>
  <p>{no_warranty_text}</p>
</section>
<section class="card">
  <h2>{no_liability}</h2>
  <p>{no_liability_text}</p>
  <p>{fallback_text}</p>
</section>
<section class="card">
  <h2>{acceptable_use}</h2>
  <p>{acceptable_use_text}</p>
</section>
<section class="card">
  <h2>{changes}</h2>
  <p>{changes_text}</p>
  <p>{legal_note}</p>
</section>
"#,
            no_warranty = i18n.t_attr("pages.terms.no_warranty", "No Warranty"),
            no_warranty_text = i18n.t_attr("pages.terms.no_warranty_text", "This service and all generated outputs are provided as-is and as-available."),
            no_liability = i18n.t_attr("pages.terms.no_liability", "No Liability"),
            no_liability_text = i18n.t_attr("pages.terms.no_liability_text", "We are not responsible for downtime, outages, degraded performance, broken links, cache behavior, lost data, corrupted objects, third-party provider failures, or any direct or indirect damages arising from your use of the service."),
            fallback_text = i18n.t_attr("pages.terms.fallback_text", "If you depend on these avatars in production, you should implement your own fallback behavior, caching strategy, and availability plan."),
            acceptable_use = i18n.t_attr("pages.terms.acceptable_use", "Acceptable Use"),
            acceptable_use_text = i18n.t_attr("pages.terms.acceptable_use_text", "Do not overload the service, bypass rate limits or cache controls, generate abusive traffic, or use the service for illegal activity."),
            changes = i18n.t_attr("pages.terms.changes", "Changes"),
            changes_text = i18n.t_attr("pages.terms.changes_text", "We may change, limit, suspend, or discontinue the public service at any time and without notice."),
            legal_note = i18n.t_attr("pages.terms.legal_note", "This page is operational guidance, not legal advice."),
        ),
        csp_nonce,
        telemetry_enabled,
        i18n,
    })
}

fn render_privacy_html(csp_nonce: &CspNonce, telemetry_enabled: bool, i18n: I18n) -> String {
    render_page_html(PageHtmlParams {
        page_title: i18n.t("pages.privacy.title", "Privacy"),
        description: i18n.t("pages.privacy.lead", "Privacy notice for hashavatar.app covering request data and logs."),
        path: "/privacy",
        eyebrow: i18n.t("pages.privacy.eyebrow", "Privacy Notice"),
        lead: i18n.t("pages.privacy.lead", "The service is intentionally simple, but a public avatar API still receives some request data in order to function. This page describes that practical baseline."),
        body: format!(r#"
<section class="card">
  <h2>{receives}</h2>
  <ul>
    <li>{receives_identity}</li>
    <li>{receives_parameters}</li>
    <li>{receives_http_metadata}</li>
  </ul>
</section>
<section class="card">
  <h2>{stores}</h2>
  <p>{stores_text}</p>
</section>
<section class="card">
  <h2>{telemetry}</h2>
  <p>{telemetry_text}</p>
  <p>{telemetry_limits}</p>
</section>
<section class="card">
  <h2>{logging}</h2>
  <p>{logging_text}</p>
</section>
<section class="card">
  <h2>{avoid}</h2>
  <p>{avoid_text}</p>
</section>
<section class="card">
  <h2>{repository}</h2>
  <p>{repository_text} <a class="inline-link" href="https://github.com/valkyoth/hashavatar-website" target="_blank" rel="noreferrer">{repo_label}</a> · <a class="inline-link" href="https://crates.io/crates/hashavatar/" target="_blank" rel="noreferrer">{crate_label}</a></p>
</section>
<section class="card">
  <h2>{translations}</h2>
  <p>{translations_text} <a class="inline-link" href="https://github.com/valkyoth/hashavatar-website/tree/main/config/i18n/keys" target="_blank" rel="noreferrer">{translations_link}</a></p>
</section>
"#,
            receives = i18n.t_attr("pages.privacy.receives", "What The Service Receives"),
            receives_identity = i18n.t_attr("pages.privacy.receives_identity", "the opaque identifier you put in the request, such as an internal id, username, or one-way hash"),
            receives_parameters = i18n.t_attr("pages.privacy.receives_parameters", "request parameters such as avatar type, style options, size, format, and background"),
            receives_http_metadata = i18n.t_attr("pages.privacy.receives_http_metadata", "standard HTTP metadata handled by the server, reverse proxy, and CDN, such as IP address, user agent, referrer, and request timing"),
            stores = i18n.t_attr("pages.privacy.stores", "What The App Itself Stores"),
            stores_text = i18n.t_attr("pages.privacy.stores_text", "The application does not require user accounts and does not set application cookies by default."),
            telemetry = i18n.t_attr("pages.privacy.telemetry", "Privacy-Preserving Telemetry"),
            telemetry_text = i18n.t_attr("pages.privacy.telemetry_text", "If telemetry is enabled by the operator, the app emits aggregate OpenTelemetry metrics."),
            telemetry_limits = i18n.t_attr("pages.privacy.telemetry_limits", "Telemetry does not include raw identifiers, tenant or style namespace values, IP addresses, user agents, referrers, full URLs, cookies, or free-form text."),
            logging = i18n.t_attr("pages.privacy.logging", "Logging And Infrastructure"),
            logging_text = i18n.t_attr("pages.privacy.logging_text", "The app does not save generated avatars. Browsers and CDNs such as Cloudflare may cache public images. Access logs can contain the full URL, including your ID."),
            avoid = i18n.t_attr("pages.privacy.avoid", "What To Avoid Sending"),
            avoid_text = i18n.t_attr("pages.privacy.avoid_text", "Email-shaped identifiers are accepted for compatibility, but URLs can appear in infrastructure logs."),
            repository = i18n.t_attr("pages.privacy.repository", "Repository And Crate"),
            repository_text = i18n.t_attr("pages.privacy.repository_text", "You can inspect the website implementation in the public GitHub repository and the reusable avatar renderer in the Rust crate."),
            translations = i18n.t_attr("pages.privacy.translations", "Translation Notice"),
            translations_text = i18n.t_attr("pages.privacy.translations_text", "Website translations are AI-assisted and best effort. If you see wording that should be improved, contributions are welcome on GitHub."),
            translations_link = i18n.t_attr("pages.privacy.translations_link", "Improve translations"),
            repo_label = i18n.t_attr("nav.repository", "Repository"),
            crate_label = i18n.t_attr("nav.rust_crate", "Rust Crate"),
        ),
        csp_nonce,
        telemetry_enabled,
        i18n,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OgQuery {
    id: Option<String>,
    tenant: Option<String>,
    style_version: Option<String>,
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AvatarQuery {
    id: Option<String>,
    kind: Option<String>,
    background: Option<String>,
    accessory: Option<String>,
    color: Option<String>,
    expression: Option<String>,
    shape: Option<String>,
    format: Option<String>,
    algorithm: Option<String>,
    size: Option<u32>,
    tenant: Option<String>,
    style_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PathAvatar {
    kind: String,
    identity: String,
    format: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AvatarRequestFormat {
    Webp,
}

impl AvatarRequestFormat {
    fn as_str(self) -> &'static str {
        match self {
            Self::Webp => "webp",
        }
    }
}

impl std::fmt::Display for AvatarRequestFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AvatarRequestFormat {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "webp" => Ok(Self::Webp),
            _ => Err(INVALID_AVATAR_FORMAT_MESSAGE),
        }
    }
}

#[derive(Clone)]
struct AvatarRequest {
    identity: String,
    namespace_tenant: String,
    namespace_style: String,
    kind: AvatarKind,
    background: AvatarBackground,
    accessory: Option<AvatarAccessory>,
    color: AvatarColor,
    expression: AvatarExpression,
    shape: AvatarShape,
    format: AvatarRequestFormat,
    size: u32,
}

impl std::fmt::Debug for AvatarRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AvatarRequest")
            .field("identity", &"[redacted]")
            .field("namespace_tenant", &self.namespace_tenant)
            .field("namespace_style", &self.namespace_style)
            .field("kind", &self.kind)
            .field("background", &self.background)
            .field("accessory", &self.accessory)
            .field("color", &self.color)
            .field("expression", &self.expression)
            .field("shape", &self.shape)
            .field("format", &self.format)
            .field("size", &self.size)
            .finish()
    }
}

impl Default for AvatarRequest {
    fn default() -> Self {
        Self {
            identity: DEFAULT_ID.to_string(),
            namespace_tenant: DEFAULT_NAMESPACE_TENANT.to_string(),
            namespace_style: DEFAULT_NAMESPACE_STYLE.to_string(),
            kind: AvatarKind::Cat,
            background: AvatarBackground::Themed,
            accessory: DEFAULT_ACCESSORY,
            color: DEFAULT_COLOR,
            expression: DEFAULT_EXPRESSION,
            shape: DEFAULT_SHAPE,
            format: AvatarRequestFormat::Webp,
            size: DEFAULT_SIZE,
        }
    }
}

impl AvatarRequest {
    fn canonical_url(&self) -> String {
        image_url(
            AVATAR_ENDPOINT,
            &self.identity,
            &self.namespace_tenant,
            &self.namespace_style,
            &[
                ("algorithm", DEFAULT_HASH_ALGORITHM),
                ("kind", self.kind.as_str()),
                ("background", self.background.as_str()),
                ("accessory", accessory_name(self.effective_accessory())),
                ("color", self.color.as_str()),
                ("expression", self.effective_expression().as_str()),
                ("shape", self.shape.as_str()),
                ("format", self.format.as_str()),
                ("size", &self.size.to_string()),
            ],
        )
    }

    fn from_query(query: AvatarQuery) -> Result<Self, String> {
        validate_hash_algorithm(query.algorithm.as_deref())?;
        let format = match query.format.as_deref().map(str::trim) {
            Some(raw) if !raw.is_empty() => AvatarRequestFormat::from_str(raw)
                .map_err(|_| INVALID_AVATAR_FORMAT_MESSAGE.to_string())?,
            _ => AvatarRequestFormat::Webp,
        };

        let request = Self {
            identity: query
                .id
                .map(|value| value.trim().to_string())
                .unwrap_or_else(|| DEFAULT_ID.to_string()),
            namespace_tenant: query
                .tenant
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| DEFAULT_NAMESPACE_TENANT.to_string()),
            namespace_style: query
                .style_version
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| DEFAULT_NAMESPACE_STYLE.to_string()),
            kind: parse_avatar_option(
                query.kind.as_deref(),
                AvatarKind::Cat,
                INVALID_AVATAR_KIND_MESSAGE,
            )?,
            background: parse_avatar_option(
                query.background.as_deref(),
                AvatarBackground::Themed,
                INVALID_AVATAR_BACKGROUND_MESSAGE,
            )?,
            accessory: parse_accessory_option(query.accessory.as_deref(), DEFAULT_ACCESSORY)?,
            color: parse_avatar_option(
                query.color.as_deref(),
                DEFAULT_COLOR,
                INVALID_AVATAR_COLOR_MESSAGE,
            )?,
            expression: parse_avatar_option(
                query.expression.as_deref(),
                DEFAULT_EXPRESSION,
                INVALID_AVATAR_EXPRESSION_MESSAGE,
            )?,
            shape: parse_avatar_option(
                query.shape.as_deref(),
                DEFAULT_SHAPE,
                INVALID_AVATAR_SHAPE_MESSAGE,
            )?,
            format,
            size: query.size.unwrap_or(DEFAULT_SIZE),
        };
        request.validate()?;
        Ok(request)
    }

    fn validate(&self) -> Result<(), String> {
        validate_identity(self.identity.trim())?;
        validate_namespace_component("tenant", &self.namespace_tenant)?;
        validate_namespace_component("style_version", &self.namespace_style)?;
        if !(MIN_SIZE..=MAX_SIZE).contains(&self.size) {
            return Err(format!("size must be between {MIN_SIZE} and {MAX_SIZE}"));
        }
        Ok(())
    }

    fn effective_accessory(&self) -> Option<AvatarAccessory> {
        self.accessory.filter(|accessory| {
            self.kind
                .capabilities()
                .supports_accessory_slot(accessory.slot())
        })
    }

    fn effective_expression(&self) -> AvatarExpression {
        if self.kind.capabilities().supports_expressions() {
            self.expression
        } else {
            DEFAULT_EXPRESSION
        }
    }

    fn avatar_style(&self) -> Result<AvatarStyle, String> {
        let accessories = match self.effective_accessory() {
            Some(accessory) => AccessoryStack::from_slice(&[accessory])
                .map_err(|_| INVALID_AVATAR_RENDER_MESSAGE.to_string())?,
            None => AccessoryStack::new(),
        };
        Ok(AvatarStyle::new(self.kind, self.background, self.shape)
            .with_palette(self.color)
            .with_expression(self.effective_expression())
            .with_accessories(accessories)
            .with_resolution_policy(StyleResolutionPolicy::AutomaticFallback))
    }
}

struct HeaderName;

impl HeaderName {
    fn cdn_cache_control() -> axum::http::HeaderName {
        axum::http::HeaderName::from_static("cdn-cache-control")
    }

    fn cloudflare_cache_control() -> axum::http::HeaderName {
        axum::http::HeaderName::from_static("cloudflare-cdn-cache-control")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt as _;

    async fn response_text(response: Response) -> String {
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .expect("response body");
        std::str::from_utf8(&body).expect("utf8 body").to_string()
    }

    fn test_state() -> AppState {
        AppState {
            trusted_proxies: TrustedProxies::default(),
            rate_limiter: RateLimiter::with_capacity(64),
            render_slots: Arc::new(Semaphore::new(RENDER_BUDGET)),
            metrics: Metrics::default(),
            observability: Observability::disabled(),
        }
    }

    async fn get_image(app: &Router, path: &str, validator: Option<&str>) -> Response {
        request_image(app, "GET", path, validator).await
    }

    async fn request_image(
        app: &Router,
        method: &str,
        path: &str,
        validator: Option<&str>,
    ) -> Response {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 8080))));
        if let Some(tag) = validator {
            builder = builder.header(header::IF_NONE_MATCH, tag);
        }
        let request = builder.body(axum::body::Body::empty()).unwrap();
        app.clone().oneshot(request).await.unwrap()
    }

    async fn telemetry_request(app: &Router, body: String) -> Response {
        let mut request = axum::http::Request::builder()
            .method("POST")
            .uri("/telemetry/click")
            .header(header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body))
            .expect("telemetry request");
        request.extensions_mut().insert(ConnectInfo(
            "127.0.0.1:8080"
                .parse::<SocketAddr>()
                .expect("peer address"),
        ));
        app.clone()
            .oneshot(request)
            .await
            .expect("telemetry response")
    }

    fn test_avatar_request(format: AvatarRequestFormat) -> AvatarRequest {
        AvatarRequest {
            format,
            ..AvatarRequest::default()
        }
    }

    fn avatar_url_at_size(size: u32) -> String {
        AvatarRequest {
            size,
            ..AvatarRequest::default()
        }
        .canonical_url()
    }

    #[tokio::test]
    async fn rate_limiter_enforces_per_key_limit() {
        let limiter = RateLimiter::with_capacity(8);
        let key = "avatar:127.0.0.1:public:cat".to_string();

        assert!(limiter.check(key.clone(), 2).await.is_ok());
        assert!(limiter.check(key.clone(), 2).await.is_ok());
        let retry_after = limiter
            .check(key, 2)
            .await
            .expect_err("third request should be rate limited");
        assert!((1..=60).contains(&retry_after));
    }

    #[tokio::test]
    async fn rate_limiter_smooths_window_boundary_bursts() {
        let limiter = RateLimiter::with_capacity(8);
        let key = "avatar:127.0.0.1".to_string();
        let start = Instant::now();

        assert!(limiter.check_at(key.clone(), 4, start).await.is_ok());
        assert!(
            limiter
                .check_at(key.clone(), 4, start + Duration::from_secs(58))
                .await
                .is_ok()
        );
        assert!(
            limiter
                .check_at(key.clone(), 4, start + Duration::from_secs(59))
                .await
                .is_ok()
        );
        assert!(
            limiter
                .check_at(key.clone(), 4, start + Duration::from_secs(59))
                .await
                .is_ok()
        );

        let retry_after = limiter
            .check_at(key, 4, start + RATE_LIMIT_WINDOW)
            .await
            .expect_err("previous-window traffic should still count at the boundary");

        assert_eq!(retry_after, 1);
    }

    #[tokio::test]
    async fn retry_after_tracks_the_next_available_avatar_slot() {
        let limiter = RateLimiter::with_capacity(8);
        let key = "avatar:127.0.0.1".to_string();
        let start = Instant::now();
        let limit = RateLimitRoute::Avatar.limit();
        for _ in 0..limit {
            assert!(limiter.check_at(key.clone(), limit, start).await.is_ok());
        }
        let check = |ms| limiter.check_at(key.clone(), limit, start + Duration::from_millis(ms));
        assert_eq!(check(10_250).await, Err(50));
        assert_eq!(check(59_900).await, Err(1));
        assert_eq!(check(60_000).await, Err(1));
        assert_eq!(check(60_250).await, Ok(()));
        assert_eq!(check(60_250).await, Err(1));
        assert_eq!(check(61_250).await, Ok(()));
    }

    #[tokio::test]
    async fn rate_limiter_evicts_oldest_bucket_at_capacity() {
        let limiter = RateLimiter::with_capacity(128);
        let keys = same_rate_limit_shard_keys(&limiter, 3);
        let first = keys[0].clone();
        let second = keys[1].clone();
        let third = keys[2].clone();

        assert!(limiter.check(first.clone(), 1).await.is_ok());
        assert!(limiter.check(second, 1).await.is_ok());
        assert_eq!(limiter.len().await, 2);

        assert!(limiter.check(third, 1).await.is_ok());
        assert_eq!(limiter.len().await, 2);

        assert!(limiter.check(first, 1).await.is_ok());
        assert_eq!(limiter.len().await, 2);
    }

    #[tokio::test]
    async fn rate_limiter_bounds_unique_attacker_keys() {
        let limiter = RateLimiter::with_capacity(32);

        for idx in 0..1_000 {
            assert!(
                limiter
                    .check(format!("avatar:spoofed-{idx}:tenant-{idx}:cat"), 1)
                    .await
                    .is_ok()
            );
        }

        assert_eq!(limiter.len().await, 32);
    }

    #[test]
    fn rate_limiter_capacity_is_churn_resistant() {
        let capacity = MAX_RATE_LIMIT_BUCKETS;
        assert!(capacity >= 65_536);
    }

    #[tokio::test]
    async fn render_concurrency_has_process_wide_backpressure() {
        assert_eq!(RENDER_BUDGET, 16);
        assert_eq!(OG_RENDER_UNITS, 4);
        assert_eq!(
            [64, 256, 257, 512, 513, 1024].map(render_units),
            [1, 1, 2, 2, 4, 4]
        );
        let state = test_state();
        let app = app_router(state.clone());
        let large = state.render_slots.try_acquire_many(13).unwrap();
        let og = "/og.png?id=demo-42&tenant=public&kind=cat";
        for path in [avatar_url_at_size(1024).as_str(), og] {
            let response = get_image(&app, path, None).await;
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE, "{path}");
            assert_eq!(response.headers()[header::RETRY_AFTER], "1");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "no-store, max-age=0"
            );
        }
        let medium = state.render_slots.try_acquire_many(2).unwrap();
        assert_eq!(
            get_image(&app, &avatar_url_at_size(512), None)
                .await
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            get_image(&app, &default_avatar_url(), None).await.status(),
            StatusCode::OK
        );
        assert_eq!(state.render_slots.available_permits(), 1);
        drop((medium, large));
        assert_eq!(get_image(&app, og, None).await.status(), StatusCode::OK);
        assert_eq!(state.render_slots.available_permits(), RENDER_BUDGET);
    }

    #[test]
    fn blocking_tasks_hold_permits_until_render_completion() {
        let source = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"));
        let generate_source = source
            .split("async fn generate_avatar_asset(")
            .nth(1)
            .and_then(|after_name| after_name.split("fn build_avatar_asset(").next())
            .expect("generate_avatar_asset source should be present");
        let og_source = source
            .split("async fn og_png(")
            .nth(1)
            .and_then(|after_name| after_name.split("enum OgPngError").next())
            .expect("og_png source should be present");

        assert!(generate_source.contains("let _render_permit = render_permit;"));
        assert!(og_source.contains("let _render_permit = render_permit;"));
    }

    #[test]
    fn rate_limiter_uses_sharded_hot_path() {
        let limiter = RateLimiter::default();
        assert_eq!(limiter.shards.len(), RATE_LIMIT_SHARDS);
        for shard in limiter.shards.iter() {
            assert_eq!(shard.blocking_lock().buckets.cap().get(), 1_024);
        }
        assert_eq!(
            format!("{:016x}", stable_shard_hash("avatar:8.8.8.8")),
            "f0d0ef909ee80665"
        );
    }

    #[test]
    fn rate_limit_key_is_route_and_ip_scoped() {
        assert_eq!(
            rate_limit_key(RateLimitRoute::Avatar, "203.0.113.10"),
            "avatar:203.0.113.10"
        );
        assert_eq!(
            rate_limit_key(RateLimitRoute::OgImage, "203.0.113.10"),
            "og-image:203.0.113.10"
        );
    }

    #[tokio::test]
    async fn rate_limit_response_includes_retry_after() {
        let state = test_state();
        let headers = HeaderMap::new();
        let peer_ip = IpAddr::from([203, 0, 113, 10]);

        for _ in 0..RateLimitRoute::OgImage.limit() {
            assert!(
                enforce_limits(&state, &headers, peer_ip, RateLimitRoute::OgImage)
                    .await
                    .is_ok()
            );
        }

        let response = enforce_limits(&state, &headers, peer_ip, RateLimitRoute::OgImage)
            .await
            .expect_err("request should be rate limited");

        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-store, max-age=0")
        );
        assert_eq!(
            response
                .headers()
                .get("x-ratelimit-limit")
                .and_then(|value| value.to_str().ok()),
            Some("60")
        );
        assert_eq!(
            response
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|value| value.to_str().ok()),
            Some("0")
        );
        let retry_after = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .expect("retry-after should be a second count");
        assert!((1..=60).contains(&retry_after));
        assert_eq!(state.metrics.limited_total.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn rate_limiter_uses_non_poisoning_async_mutex() {
        let limiter = RateLimiter::with_capacity(2);
        let shard_index = limiter.shard_index_for("after-poison");
        let shards = limiter.shards.clone();

        let task = tokio::spawn(async move {
            let _guard = shards[shard_index].lock().await;
            panic!("poison rate limiter lock");
        });
        assert!(task.await.expect_err("task should panic").is_panic());

        assert!(limiter.check("after-poison".to_string(), 1).await.is_ok());
    }

    fn same_rate_limit_shard_keys(limiter: &RateLimiter, count: usize) -> Vec<String> {
        let mut by_shard = std::collections::BTreeMap::<usize, Vec<String>>::new();
        for idx in 0..10_000 {
            let key = format!("key-{idx}");
            let shard = limiter.shard_index_for(&key);
            let keys = by_shard.entry(shard).or_default();
            keys.push(key);
            if keys.len() == count {
                return keys.clone();
            }
        }

        panic!("failed to find enough keys for one rate-limit shard");
    }

    #[test]
    fn metrics_endpoint_is_loopback_only() {
        assert!(is_loopback_peer(
            "127.0.0.1:8080".parse().expect("ipv4 loopback")
        ));
        assert!(is_loopback_peer(
            "[::1]:8080".parse().expect("ipv6 loopback")
        ));
        assert!(is_loopback_peer(
            "[::ffff:127.0.0.1]:8080"
                .parse()
                .expect("mapped ipv4 loopback")
        ));
        assert!(!is_loopback_peer(
            "198.51.100.10:8080".parse().expect("remote peer")
        ));
    }

    #[test]
    fn otlp_runtime_switch_accepts_enabled_disabled_values() {
        assert!(otlp_enabled_from_vars(|name| {
            (name == "HASHAVATAR_OTLP").then(|| "enabled".to_string())
        }));
        assert!(otlp_enabled_from_vars(|name| {
            (name == "HASHAVATAR_OTEL_ENABLED").then(|| "true".to_string())
        }));
        assert!(!otlp_enabled_from_vars(|name| {
            (name == "HASHAVATAR_OTLP_ENABLED").then(|| "disabled".to_string())
        }));
        assert!(!otlp_enabled_from_vars(|_| None));
    }

    #[test]
    fn otlp_endpoint_requires_https_except_local_collectors() {
        assert!(otlp_endpoint_is_secure_or_local(
            "https://collector.example.com/v1/metrics"
        ));
        assert!(otlp_endpoint_is_secure_or_local(
            "http://localhost:4318/v1/metrics"
        ));
        assert!(otlp_endpoint_is_secure_or_local(
            "http://127.0.0.1:4318/v1/metrics"
        ));
        assert!(otlp_endpoint_is_secure_or_local(
            "http://[::1]:4318/v1/metrics"
        ));
        assert!(!otlp_endpoint_is_secure_or_local(
            "http://localhost.example.com/v1/metrics"
        ));
        assert!(!otlp_endpoint_is_secure_or_local(
            "http://collector.example.com/v1/metrics"
        ));
        for invalid in [
            "https://",
            "https://user:password@collector.example.com",
            "http://localhost:invalid/v1/metrics",
            "https://collector.example.com/#fragment",
        ] {
            assert!(!otlp_endpoint_is_secure_or_local(invalid));
        }
    }

    #[test]
    fn visible_page_events_are_allow_listed_and_clamped() {
        let event = Observability::validate_visible_event(VisiblePageEvent {
            route: "/".to_string(),
            section: "home",
            seconds: MAX_VISIBLE_SECONDS + 1,
        })
        .expect("home visible event should be accepted");

        assert_eq!(event.seconds, MAX_VISIBLE_SECONDS);
        assert!(
            Observability::validate_visible_event(VisiblePageEvent {
                route: "/v1/avatar".to_string(),
                section: "avatar",
                seconds: 10,
            })
            .is_none()
        );
        assert_eq!(visible_section_from_str("docs"), Some("docs"));
        assert_eq!(visible_section_from_str("unknown"), None);
        assert!(is_allowed_locale_id("en-EU"));
        assert!(is_allowed_locale_id("de-DE"));
        assert!(is_allowed_locale_id("es-ES"));
        assert!(is_allowed_locale_id("it-IT"));
        assert!(is_allowed_locale_id("pl-PL"));
        assert!(is_allowed_locale_id("cs-CZ"));
        assert!(is_allowed_locale_id("sk-SK"));
        assert!(is_allowed_locale_id("sq-AL"));
        assert!(is_allowed_locale_id("bs-BA"));
        assert!(is_allowed_locale_id("mk-MK"));
        assert!(is_allowed_locale_id("mt-MT"));
        assert!(is_allowed_locale_id("hy-AM"));
        assert!(is_allowed_locale_id("ka-GE"));
        assert!(is_allowed_locale_id("az-AZ"));
        assert!(is_allowed_locale_id("kk-KZ"));
        assert!(is_allowed_locale_id("uz-UZ"));
        assert!(is_allowed_locale_id("ky-KG"));
        assert!(is_allowed_locale_id("tg-TJ"));
        assert!(is_allowed_locale_id("tk-TM"));
        assert!(is_allowed_locale_id("ps-AF"));
        assert!(is_allowed_locale_id("ckb-IQ"));
        assert!(is_allowed_locale_id("ku-TR"));
        assert!(is_allowed_locale_id("ti-ER"));
        assert!(is_allowed_locale_id("rw-RW"));
        assert!(is_allowed_locale_id("mg-MG"));
        assert!(is_allowed_locale_id("sn-ZW"));
        assert!(is_allowed_locale_id("xh-ZA"));
        assert!(!is_allowed_locale_id("nn-NO"));
    }

    #[test]
    fn telemetry_events_use_bounded_allow_listed_labels() {
        assert!(is_allowed_click("github", "repository"));
        assert!(is_allowed_click("outbound", "crate"));
        assert!(is_allowed_click("action", "copy-url"));
        assert!(!is_allowed_click(
            "github",
            "https://github.com/valkyoth/hashavatar-website"
        ));
        assert!(!is_allowed_click("action", "custom-user-input"));

        let style = avatar_telemetry_style_from_payload(&AvatarGenerateTelemetryPayload {
            locale: "en-EU".to_string(),
            kind: "paws".to_string(),
            background: "themed".to_string(),
            accessory: "glasses".to_string(),
            color: "gold".to_string(),
            expression: "happy".to_string(),
            shape: "circle".to_string(),
            size: 256,
        })
        .expect("bounded style telemetry payload should parse");

        assert_eq!(style.kind, AvatarKind::Paws);
        assert_eq!(style.accessory, DEFAULT_ACCESSORY);
        assert_eq!(style.expression, DEFAULT_EXPRESSION);
        assert_eq!(style.size_bucket, "256-511");
        assert!(
            avatar_telemetry_style_from_payload(&AvatarGenerateTelemetryPayload {
                locale: "en-EU".to_string(),
                kind: "<script>".to_string(),
                background: "themed".to_string(),
                accessory: "none".to_string(),
                color: "default".to_string(),
                expression: "default".to_string(),
                shape: "square".to_string(),
                size: 256,
            })
            .is_err()
        );
    }

    #[tokio::test]
    async fn telemetry_rate_limit_runs_before_json_extraction() {
        let app = app_router(test_state());

        for _ in 0..RateLimitRoute::Telemetry.limit() {
            let response = telemetry_request(&app, "{".to_string()).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }

        let response = telemetry_request(&app, "{".to_string()).await;

        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn request_bodies_are_limited_to_four_kibibytes() {
        let app = app_router(test_state());

        let response = telemetry_request(&app, "x".repeat(MAX_REQUEST_BODY_BYTES + 1)).await;

        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn healthz_only_exposes_liveness() {
        let response = healthz().await.into_response();

        assert_eq!(response.status(), StatusCode::OK);
        let body = response_text(response).await;
        let payload: serde_json::Value =
            serde_json::from_str(&body).expect("healthz should return json");

        assert_eq!(payload, serde_json::json!({"status": "ok"}));
        assert!(payload.get("service").is_none());
        assert!(payload.get("style_version").is_none());
    }

    #[test]
    fn metrics_generation_duration_saturates_at_u64_max() {
        let metrics = Metrics::default();

        metrics
            .generation_millis_total
            .store(u64::MAX - 10, Ordering::Relaxed);
        metrics.observe_generation(Duration::from_millis(25));

        assert_eq!(
            metrics.generation_millis_total.load(Ordering::Relaxed),
            u64::MAX
        );

        metrics.observe_generation(Duration::from_secs(u64::MAX));

        assert_eq!(
            metrics.generation_millis_total.load(Ordering::Relaxed),
            u64::MAX
        );
    }

    #[test]
    fn content_security_policy_uses_nonce_without_unsafe_inline() {
        let nonce = CspNonce("testnonce".to_string());
        let policy = content_security_policy(&nonce);

        assert!(policy.contains("style-src 'nonce-testnonce';"));
        assert!(policy.contains("script-src 'nonce-testnonce';"));
        assert!(!policy.contains("unsafe-inline"));
    }

    #[tokio::test]
    async fn only_generator_pages_allow_same_origin_clipboard_writes() {
        let app = app_router(test_state());
        for (path, status, html, can_copy) in [
            ("/", 200, true, true),
            ("/de", 200, true, true),
            ("/ar/", 200, true, true),
            ("/help", 200, true, false),
            ("/fr/docs", 200, true, false),
            ("/privacy", 200, true, false),
            ("/de/terms", 200, true, false),
            ("/unknown-locale/", 404, false, false),
            ("/unknown-locale/help", 404, false, false),
            ("/healthz", 200, false, false),
            ("/docs/openapi.json", 200, false, false),
        ] {
            let request = Request::builder()
                .uri(path)
                .body(axum::body::Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{path}");
            let headers = response.headers();
            let policy = headers
                .get_all("permissions-policy")
                .iter()
                .map(|value| value.to_str().unwrap())
                .collect::<Vec<_>>()
                .join(", ");
            assert!(policy.contains("clipboard-read=()"), "{path}");
            assert_eq!(
                policy.contains("clipboard-write=(self)"),
                can_copy,
                "{path}"
            );
            assert_eq!(policy.contains("clipboard-write=()"), !can_copy, "{path}");
            let csp = headers["content-security-policy"].to_str().unwrap();
            assert_eq!(csp.contains("'nonce-"), html, "{path}");
            if !html {
                assert_eq!(csp, static_content_security_policy());
            }
        }
    }

    #[test]
    fn locale_config_loads_requested_languages() {
        assert_eq!(default_locale().locale_id, "en-EU");
        assert_eq!(locales().len(), 112);
        assert_eq!(locale_by_prefix("en-gb").unwrap().locale_id, "en-GB");
        assert_eq!(locale_by_prefix("en-us").unwrap().locale_id, "en-US");
        assert_eq!(locale_by_prefix("fr").unwrap().display_name, "Français");
        assert_eq!(locale_by_prefix("de").unwrap().display_name, "Deutsch");
        assert_eq!(locale_by_prefix("sv").unwrap().display_name, "Svenska");
        assert_eq!(locale_by_prefix("no").unwrap().display_name, "Norsk");
        assert_eq!(locale_by_prefix("nl").unwrap().display_name, "Nederlands");
        assert_eq!(locale_by_prefix("fi").unwrap().display_name, "Suomi");
        assert_eq!(locale_by_prefix("is").unwrap().display_name, "Íslenska");
        assert_eq!(locale_by_prefix("es").unwrap().display_name, "Español");
        assert_eq!(locale_by_prefix("pt").unwrap().display_name, "Português");
        assert_eq!(locale_by_prefix("it").unwrap().display_name, "Italiano");
        assert_eq!(locale_by_prefix("ja").unwrap().display_name, "日本語");
        assert_eq!(locale_by_prefix("zh").unwrap().display_name, "简体中文");
        assert_eq!(locale_by_prefix("zh-tw").unwrap().display_name, "繁體中文");
        assert_eq!(locale_by_prefix("vi").unwrap().display_name, "Tiếng Việt");
        assert_eq!(locale_by_prefix("th").unwrap().display_name, "ไทย");
        assert_eq!(locale_by_prefix("hi").unwrap().display_name, "हिन्दी");
        assert_eq!(locale_by_prefix("bn").unwrap().display_name, "বাংলা");
        assert_eq!(locale_by_prefix("ta").unwrap().display_name, "தமிழ்");
        assert_eq!(locale_by_prefix("eo").unwrap().display_name, "Esperanto");
        assert_eq!(locale_by_prefix("da").unwrap().display_name, "Dansk");
        assert_eq!(locale_by_prefix("la").unwrap().display_name, "Latina");
        assert_eq!(
            locale_by_prefix("gsw").unwrap().display_name,
            "Schwiizerdütsch"
        );
        assert_eq!(locale_by_prefix("ko").unwrap().display_name, "한국어");
        assert_eq!(locale_by_prefix("ru").unwrap().display_name, "Русский");
        assert_eq!(locale_by_prefix("uk").unwrap().display_name, "Українська");
        assert_eq!(locale_by_prefix("vlaams").unwrap().display_name, "Vlaams");
        assert_eq!(
            locale_by_prefix("fr-be").unwrap().display_name,
            "Français (Belgique)"
        );
        assert_eq!(
            locale_by_prefix("fr-ca").unwrap().display_name,
            "Français (Canada)"
        );
        assert_eq!(
            locale_by_prefix("en-ca").unwrap().display_name,
            "English (Canada)"
        );
        assert_eq!(locale_by_prefix("tr").unwrap().display_name, "Türkçe");
        assert_eq!(locale_by_prefix("lt").unwrap().display_name, "Lietuvių");
        assert_eq!(locale_by_prefix("lv").unwrap().display_name, "Latviešu");
        assert_eq!(locale_by_prefix("pl").unwrap().display_name, "Polski");
        assert_eq!(locale_by_prefix("el").unwrap().display_name, "Ελληνικά");
        assert_eq!(locale_by_prefix("hu").unwrap().display_name, "Magyar");
        assert_eq!(locale_by_prefix("et").unwrap().display_name, "Eesti");
        assert_eq!(locale_by_prefix("ovd").unwrap().display_name, "Övdalsk");
        assert_eq!(locale_by_prefix("bg").unwrap().display_name, "Български");
        assert_eq!(locale_by_prefix("cs").unwrap().display_name, "Čeština");
        assert_eq!(locale_by_prefix("hr").unwrap().display_name, "Hrvatski");
        assert_eq!(locale_by_prefix("be").unwrap().display_name, "Беларуская");
        assert_eq!(locale_by_prefix("ga").unwrap().display_name, "Gaeilge");
        assert_eq!(
            locale_by_prefix("lb").unwrap().display_name,
            "Lëtzebuergesch"
        );
        assert_eq!(locale_by_prefix("ro").unwrap().display_name, "Română");
        assert_eq!(locale_by_prefix("sr").unwrap().display_name, "Српски");
        assert_eq!(locale_by_prefix("nap").unwrap().display_name, "Napulitano");
        assert_eq!(locale_by_prefix("sk").unwrap().display_name, "Slovenčina");
        assert_eq!(locale_by_prefix("sl").unwrap().display_name, "Slovenščina");
        assert_eq!(locale_by_prefix("fy").unwrap().display_name, "Frysk");
        assert_eq!(
            locale_by_prefix("se").unwrap().display_name,
            "Davvisámegiella"
        );
        assert_eq!(locale_by_prefix("scn").unwrap().display_name, "Sicilianu");
        assert_eq!(
            locale_by_prefix("ar").unwrap().display_name,
            "العربية الفصحى"
        );
        assert_eq!(locale_by_prefix("ar").unwrap().dir.as_deref(), Some("rtl"));
        assert_eq!(
            locale_by_prefix("ar-ae").unwrap().display_name,
            "العربية الإماراتية"
        );
        assert_eq!(
            locale_by_prefix("ar-eg").unwrap().display_name,
            "العربية المصرية"
        );
        assert_eq!(
            locale_by_prefix("ar-sa").unwrap().display_name,
            "العربية السعودية"
        );
        assert_eq!(
            locale_by_prefix("id").unwrap().display_name,
            "Bahasa Indonesia"
        );
        assert_eq!(locale_by_prefix("ur").unwrap().display_name, "اردو");
        assert_eq!(locale_by_prefix("ur").unwrap().dir.as_deref(), Some("rtl"));
        assert_eq!(locale_by_prefix("mr").unwrap().display_name, "मराठी");
        assert_eq!(locale_by_prefix("jv").unwrap().display_name, "Basa Jawa");
        assert_eq!(
            locale_by_prefix("pt-br").unwrap().display_name,
            "Português (Brasil)"
        );
        assert_eq!(
            locale_by_prefix("es-mx").unwrap().display_name,
            "Español (México)"
        );
        assert_eq!(
            locale_by_prefix("ms").unwrap().display_name,
            "Bahasa Melayu"
        );
        assert_eq!(locale_by_prefix("fil").unwrap().display_name, "Filipino");
        assert_eq!(locale_by_prefix("fa").unwrap().display_name, "فارسی");
        assert_eq!(locale_by_prefix("fa").unwrap().dir.as_deref(), Some("rtl"));
        assert_eq!(locale_by_prefix("he").unwrap().display_name, "עברית");
        assert_eq!(locale_by_prefix("he").unwrap().dir.as_deref(), Some("rtl"));
        assert_eq!(locale_by_prefix("sw").unwrap().display_name, "Kiswahili");
        assert_eq!(locale_by_prefix("pa").unwrap().display_name, "ਪੰਜਾਬੀ");
        assert_eq!(locale_by_prefix("te").unwrap().display_name, "తెలుగు");
        assert_eq!(locale_by_prefix("gu").unwrap().display_name, "ગુજરાતી");
        assert_eq!(locale_by_prefix("kn").unwrap().display_name, "ಕನ್ನಡ");
        assert_eq!(locale_by_prefix("ml").unwrap().display_name, "മലയാളം");
        assert_eq!(locale_by_prefix("ne").unwrap().display_name, "नेपाली");
        assert_eq!(locale_by_prefix("si").unwrap().display_name, "සිංහල");
        assert_eq!(locale_by_prefix("my").unwrap().display_name, "မြန်မာ");
        assert_eq!(locale_by_prefix("km").unwrap().display_name, "ភាសាខ្មែរ");
        assert_eq!(locale_by_prefix("lo").unwrap().display_name, "ລາວ");
        assert_eq!(locale_by_prefix("mn").unwrap().display_name, "Монгол");
        assert_eq!(locale_by_prefix("ha").unwrap().display_name, "Hausa");
        assert_eq!(locale_by_prefix("yo").unwrap().display_name, "Yorùbá");
        assert_eq!(locale_by_prefix("ig").unwrap().display_name, "Igbo");
        assert_eq!(locale_by_prefix("am").unwrap().display_name, "አማርኛ");
        assert_eq!(locale_by_prefix("om").unwrap().display_name, "Afaan Oromoo");
        assert_eq!(locale_by_prefix("so").unwrap().display_name, "Soomaali");
        assert_eq!(locale_by_prefix("zu").unwrap().display_name, "isiZulu");
        assert_eq!(locale_by_prefix("af").unwrap().display_name, "Afrikaans");
        assert_eq!(locale_by_prefix("ca").unwrap().display_name, "Català");
        assert_eq!(locale_by_prefix("eu").unwrap().display_name, "Euskara");
        assert_eq!(locale_by_prefix("gl").unwrap().display_name, "Galego");
        assert_eq!(locale_by_prefix("cy").unwrap().display_name, "Cymraeg");
        assert_eq!(locale_by_prefix("sq").unwrap().display_name, "Shqip");
        assert_eq!(locale_by_prefix("bs").unwrap().display_name, "Bosanski");
        assert_eq!(locale_by_prefix("mk").unwrap().display_name, "Македонски");
        assert_eq!(locale_by_prefix("mt").unwrap().display_name, "Malti");
        assert_eq!(locale_by_prefix("hy").unwrap().display_name, "Հայերեն");
        assert_eq!(locale_by_prefix("ka").unwrap().display_name, "ქართული");
        assert_eq!(locale_by_prefix("az").unwrap().display_name, "Azərbaycanca");
        assert_eq!(locale_by_prefix("kk").unwrap().display_name, "Қазақша");
        assert_eq!(locale_by_prefix("uz").unwrap().display_name, "Oʻzbekcha");
        assert_eq!(locale_by_prefix("ky").unwrap().display_name, "Кыргызча");
        assert_eq!(locale_by_prefix("tg").unwrap().display_name, "Тоҷикӣ");
        assert_eq!(locale_by_prefix("tk").unwrap().display_name, "Türkmençe");
        assert_eq!(locale_by_prefix("ps").unwrap().display_name, "پښتو");
        assert_eq!(locale_by_prefix("ps").unwrap().dir.as_deref(), Some("rtl"));
        assert_eq!(
            locale_by_prefix("ckb").unwrap().display_name,
            "کوردیی ناوەندی"
        );
        assert_eq!(locale_by_prefix("ckb").unwrap().dir.as_deref(), Some("rtl"));
        assert_eq!(locale_by_prefix("ku").unwrap().display_name, "Kurdî");
        assert_eq!(locale_by_prefix("ti").unwrap().display_name, "ትግርኛ");
        assert_eq!(locale_by_prefix("rw").unwrap().display_name, "Kinyarwanda");
        assert_eq!(locale_by_prefix("mg").unwrap().display_name, "Malagasy");
        assert_eq!(locale_by_prefix("sn").unwrap().display_name, "chiShona");
        assert_eq!(locale_by_prefix("xh").unwrap().display_name, "isiXhosa");
        assert!(locale_by_prefix("nn").is_none());
    }

    #[test]
    fn security_headers_include_modern_isolation_policy() {
        let mut html_response = Html("ok").into_response();
        apply_security_headers(
            html_response.headers_mut(),
            &content_security_policy(&CspNonce("testnonce".to_string())),
            Some(HtmlPage::Generator),
        );

        assert_eq!(
            html_response
                .headers()
                .get("cross-origin-resource-policy")
                .and_then(|value| value.to_str().ok()),
            Some("cross-origin")
        );
        assert_eq!(
            html_response
                .headers()
                .get("cross-origin-opener-policy")
                .and_then(|value| value.to_str().ok()),
            Some("same-origin")
        );
        assert_eq!(
            html_response
                .headers()
                .get("strict-transport-security")
                .and_then(|value| value.to_str().ok()),
            Some("max-age=31536000; includeSubDomains")
        );
        let permissions_policy = html_response
            .headers()
            .get("permissions-policy")
            .and_then(|value| value.to_str().ok())
            .expect("permissions policy header");
        assert!(permissions_policy.contains("usb=()"));
        assert!(permissions_policy.contains("clipboard-read=()"));
        assert_eq!(
            html_response
                .headers()
                .get("x-permitted-cross-domain-policies")
                .and_then(|value| value.to_str().ok()),
            Some("none")
        );

        let mut image_headers = cache_headers("\"etag\"");
        apply_security_headers(
            &mut image_headers,
            &content_security_policy(&CspNonce("testnonce".to_string())),
            None,
        );

        assert_eq!(
            image_headers
                .get("cross-origin-resource-policy")
                .and_then(|value| value.to_str().ok()),
            Some("cross-origin")
        );
        assert!(!image_headers.contains_key("cross-origin-opener-policy"));
        assert_eq!(
            image_headers
                .get("strict-transport-security")
                .and_then(|value| value.to_str().ok()),
            Some("max-age=31536000; includeSubDomains")
        );
    }

    #[test]
    fn error_responses_are_not_cacheable() {
        for response in [
            bad_request("bad"),
            internal_error("detail"),
            request_timeout("timeout"),
            server_busy(),
        ] {
            assert_eq!(
                response
                    .headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|value| value.to_str().ok()),
                Some("no-store, max-age=0")
            );
        }
    }

    #[test]
    fn rendered_index_applies_csp_nonce_to_inline_blocks() {
        let nonce = CspNonce("testnonce".to_string());
        let html = render_index_html(&nonce, true, i18n(default_locale()));

        assert!(html.contains(r#"<style nonce="testnonce">"#));
        assert!(html.contains(r#"<script nonce="testnonce">"#));
        assert!(html.contains(r#"<script nonce="testnonce" type="application/ld+json">"#));
        assert!(html.contains("window.hashavatarTelemetry"));
        assert!(html.contains("/telemetry/page-visible"));
        assert!(html.contains("/telemetry/avatar-generate"));
        assert!(html.contains("window.hashavatarTelemetry?.avatar({"));
        assert!(html.contains("...styleFor(kind.selectedOptions[0])"));
        assert!(!html.contains("window.hashavatarTelemetry?.avatar({\n        id:"));
    }

    #[test]
    fn rendered_index_omits_telemetry_script_when_disabled() {
        let nonce = CspNonce("testnonce".to_string());
        let html = render_index_html(&nonce, false, i18n(default_locale()));

        assert!(!html.contains("window.hashavatarTelemetry ="));
        assert!(!html.contains("/telemetry/page-visible"));
        assert!(!html.contains("/telemetry/avatar-generate"));
    }

    #[test]
    fn shared_page_heading_text_is_escaped() {
        let nonce = CspNonce("testnonce".to_string());
        let html = render_page_html(PageHtmlParams {
            page_title: "<img src=x>".to_string(),
            description: "Escaping test".to_string(),
            path: "/help",
            eyebrow: "<b>Guide</b>".to_string(),
            lead: "Use <a href=\"https://example.com\">links</a> carefully".to_string(),
            body: "<section class=\"card\"><p>Trusted body markup</p></section>".to_string(),
            csp_nonce: &nonce,
            telemetry_enabled: false,
            i18n: i18n(default_locale()),
        });

        assert!(html.contains("&lt;img src=x&gt;"));
        assert!(html.contains("&lt;b&gt;Guide&lt;/b&gt;"));
        assert!(html.contains(
            "Use &lt;a href=&quot;https://example.com&quot;&gt;links&lt;/a&gt; carefully"
        ));
        assert!(!html.contains("<h1><img src=x></h1>"));
        assert!(!html.contains(r#"<a href="https://example.com">links</a>"#));
    }

    #[test]
    fn language_switcher_links_same_page_without_touching_avatar_urls() {
        let nonce = CspNonce("testnonce".to_string());
        let german = i18n(locale_by_id("de-DE").expect("German locale"));
        let html = render_index_html(&nonce, false, german);

        assert!(html.contains(r#"<html lang="de-DE" dir="ltr">"#));
        assert!(html.contains("Öffentliche Avatare in Sekunden erzeugen"));
        assert!(html.contains(r#"<details class="language-switcher">"#));
        assert!(html.contains(r#"<input class="language-search" type="search""#));
        assert!(html.contains(r#"<div class="language-list">"#));
        let docs = render_language_switcher(german, "/docs");
        assert_eq!(docs.matches(r#"aria-current="true""#).count(), 1);
        assert!(docs.contains(r#"href="/de/docs" lang="de-DE" dir="auto" aria-current="true""#));
        for locale in locales() {
            let prefix = if locale.locale_id == DEFAULT_LOCALE_ID {
                String::new()
            } else {
                format!("/{}", locale.url_prefix)
            };
            for (document, suffix) in [(&html, "/"), (&docs, "/docs")] {
                let link = format!(
                    r#"<a href="{prefix}{suffix}" lang="{}" dir="auto""#,
                    locale.html_lang
                );
                let label =
                    escape_html_attribute(&format!("{} {}", locale.flag, locale.display_name));
                let (_, after_link) = document
                    .split_once(&link)
                    .unwrap_or_else(|| panic!("missing {link}"));
                assert!(
                    after_link
                        .split_once("</a>")
                        .unwrap()
                        .0
                        .ends_with(&format!(">{label}"))
                );
            }
        }
        assert!(html.contains(&escape_html_attribute(&default_avatar_url())));
        assert!(!html.contains("/de/v1/avatar"));
    }

    #[test]
    fn arabic_locale_renders_rtl_shell_without_reversing_urls() {
        let nonce = CspNonce("testnonce".to_string());
        let arabic = i18n(locale_by_id("ar-AE").expect("Arabic locale"));
        let html = render_index_html(&nonce, false, arabic);

        assert!(html.contains(r#"<html lang="ar-AE" dir="rtl">"#));
        assert!(html.contains("إنشاء أفاتار عام"));
        assert!(html.contains(r#"<div id="avatar-url" class="url-text">"#));
        assert!(html.contains("pre, code, .url-text"));
        assert!(html.contains("direction: ltr;"));
    }

    #[test]
    fn localized_demo_keeps_one_public_url_and_discloses_caching() {
        let nonce = CspNonce("test".into());
        let url = escape_html_attribute(&default_avatar_url());
        for locale in locales() {
            let language = i18n(locale);
            let page = render_index_html(&nonce, false, language);
            assert_eq!(page.matches(&url).count(), 3, "{}", locale.locale_id);
            assert!(
                !page.contains(DEFAULT_NAMESPACE_STYLE),
                "{}",
                locale.locale_id
            );
            let quota = language.t_attr("preview.rate_limit", "");
            assert!(!quota.trim().is_empty(), "{}", locale.locale_id);
            assert!(page.contains(&format!(r#"<span role="alert">{quota}</span>"#)));
            let notice = language.t("pages.privacy.logging_text", "");
            assert!(notice.contains("Cloudflare"), "{}", locale.locale_id);
            let policy = render_privacy_html(&nonce, false, language);
            assert!(policy.contains(&escape_html_attribute(&notice)));
            assert!(!page.contains("/v1/avatar/link"));
        }
    }

    #[test]
    fn privacy_page_documents_aggregate_telemetry_limits() {
        let nonce = CspNonce("testnonce".to_string());
        let html = render_privacy_html(&nonce, false, i18n(default_locale()));

        assert!(html.contains("Privacy-Preserving Telemetry"));
        assert!(html.contains("aggregate OpenTelemetry metrics"));
        assert!(html.contains("does not include raw identifiers"));
        assert!(html.contains("IP addresses"));
        assert!(html.contains("full URLs"));
        assert!(html.contains("Translation Notice"));
        assert!(html.contains("AI-assisted and best effort"));
        assert!(
            html.contains(
                "https://github.com/valkyoth/hashavatar-website/tree/main/config/i18n/keys"
            )
        );
        assert!(html.contains("Improve translations"));
    }

    #[test]
    fn rendered_index_exposes_avatar_style_controls() {
        let nonce = CspNonce("testnonce".to_string());
        let html = render_index_html(&nonce, false, i18n(default_locale()));

        assert!(html.contains(r#"<select id="accessory">"#));
        assert!(html.contains(r#"<select id="color">"#));
        assert!(html.contains(r#"<select id="expression">"#));
        assert!(html.contains(r#"<select id="shape">"#));
        assert!(html.contains(
            r#"value="cat" data-identity="cat@hashavatar.app" data-supports-layers="true""#
        ));
        assert!(html.contains(
            r#"value="planet" data-identity="planet@hashavatar.app" data-supports-layers="false""#
        ));
        assert!(html.contains(
            r#"value="bear" data-identity="bear@hashavatar.app" data-supports-layers="true""#
        ));
        assert!(html.contains(
            r#"value="coffee-cup" data-identity="coffee-cup@hashavatar.app" data-supports-layers="false""#
        ));
        for background in [
            "polka-dot",
            "striped",
            "checkerboard",
            "grid",
            "sunrise",
            "ocean",
            "starry",
        ] {
            assert!(
                html.contains(&format!(r#"value="{background}""#)),
                "missing background option {background}"
            );
        }
        assert!(!html.contains("algorithm-options"));
        assert!(!html.contains(r#"id="format""#));
        assert_eq!(
            html.matches("data-supports-layers=").count(),
            AvatarKind::ALL.len()
        );
        assert!(html.contains(&format!(r#"data-page-size="{PRESET_PAGE_SIZE}""#)));
        assert!(html.contains(&format!(
            r#"data-request-limit="{}" data-window-seconds="{}""#,
            RateLimitRoute::Avatar.limit(),
            RATE_LIMIT_WINDOW.as_secs()
        )));
        assert!(html.contains(&format!(r#"data-max-bytes="{MAX_ID_BYTES}""#)));
        assert!(html.contains(&format!(
            r#"data-namespace-limit="{MAX_NAMESPACE_COMPONENT_BYTES}""#
        )));
    }

    #[test]
    fn initial_demo_links_and_preview_use_one_renderable_url() {
        let url = default_avatar_url();
        let html = render_index_html(&CspNonce("test".into()), false, i18n(default_locale()));
        assert_eq!(html.matches(&escape_html_attribute(&url)).count(), 3);
        let uri = url.parse::<axum::http::Uri>().unwrap();
        let Query(query) = Query::<AvatarQuery>::try_from_uri(&uri).unwrap();
        assert_eq!(query.algorithm.as_deref(), Some("sha512"));
        assert_eq!(query.format.as_deref(), Some("webp"));
        assert!(query.style_version.is_none());
        let request = AvatarRequest::from_query(query).unwrap();
        assert_eq!(request.identity, DEFAULT_ID);
        assert_eq!(request.kind, AvatarKind::Cat);
        assert_eq!(request.namespace_style, DEFAULT_NAMESPACE_STYLE);
        assert_eq!(uri.path(), AVATAR_ENDPOINT);
        assert!(build_avatar_asset(&request).is_ok());
    }

    #[test]
    fn public_references_match_the_demo_and_renderer() {
        let api = openapi_document();
        assert_eq!(api["info"]["version"], env!("CARGO_PKG_VERSION"));
        for route in api["paths"].as_object().unwrap().values() {
            for status in ["429", "503"] {
                let headers = &route["get"]["responses"][status]["headers"];
                assert_eq!(headers["Retry-After"]["schema"]["minimum"], 1);
            }
        }
        let parameters = api["paths"][AVATAR_ENDPOINT]["get"]["parameters"]
            .as_array()
            .unwrap();
        let demo = url::Url::parse(SITE_URL)
            .unwrap()
            .join(&default_avatar_url())
            .unwrap();
        let mut defaults = demo
            .query_pairs()
            .collect::<std::collections::BTreeMap<_, _>>();
        // The form leaves the optional style blank; OpenAPI describes its effective value.
        defaults.insert("style_version".into(), DEFAULT_NAMESPACE_STYLE.into());
        let mut count = 0;
        for param in parameters.iter().filter(|p| p["in"] == "query") {
            let name = param["name"].as_str().unwrap();
            let schema = &param["schema"];
            let expected = &defaults[name];
            if name == "size" {
                assert_eq!(schema["default"], expected.parse::<u32>().unwrap());
                assert_eq!(schema["minimum"], MIN_SIZE);
                assert_eq!(schema["maximum"], MAX_SIZE);
            } else {
                assert_eq!(schema["default"], expected.as_ref(), "{name}");
            }
            if let Some(values) = schema["enum"].as_array() {
                assert!(values.contains(&schema["default"]), "{name}");
            }
            count += 1;
        }
        assert_eq!(count, defaults.len());
        let nonce = CspNonce("test".into());
        let choices = help_choices_html();
        for kind in AvatarKind::ALL {
            assert!(choices.contains(&format!("<code>{}</code>", kind.as_str())));
        }
        for locale in locales() {
            let help = render_help_html(&nonce, false, i18n(locale));
            assert!(help.contains(&choices), "{}", locale.locale_id);
            assert!(!help.contains(DEFAULT_NAMESPACE_STYLE));
            let docs = render_docs_html(&nonce, false, i18n(locale));
            assert!(!docs.contains(DEFAULT_NAMESPACE_STYLE));
            assert!(docs.contains("style_version=brand-1"));
            assert!(docs.contains(concat!("hashavatar.app ", env!("CARGO_PKG_VERSION"))));
            assert!(docs.contains("/docs/openapi.json"));
        }
    }

    #[test]
    fn public_docs_do_not_advertise_metrics_as_public_api() {
        let nonce = CspNonce("testnonce".to_string());
        let index_html = render_index_html(&nonce, false, i18n(default_locale()));
        let docs_html = render_docs_html(&nonce, false, i18n(default_locale()));
        let openapi = openapi_document();

        assert!(!index_html.contains(r#"href="/metrics""#));
        assert!(docs_html.contains("loopback-only"));
        assert!(docs_html.contains("returns 404 to non-local peers"));
        assert!(openapi["paths"].get("/metrics").is_none());
        assert_eq!(openapi["paths"].as_object().unwrap().len(), 3);
        assert!(openapi["paths"][AVATAR_ENDPOINT]["get"].is_object());
        assert_eq!(
            openapi["paths"][AVATAR_ENDPOINT],
            openapi["paths"]["/v1/avatar"]
        );
        assert!(openapi["paths"].get("/v1/avatar/link").is_none());
        assert!(docs_html.contains(AVATAR_ENDPOINT));
    }

    #[test]
    fn og_png_handler_offloads_rendering() {
        let source = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"));
        let handler = source
            .split("async fn og_png(")
            .nth(1)
            .and_then(|after_name| after_name.split("enum OgPngError").next())
            .expect("og_png handler should be present");

        assert!(handler.contains("validate_identity(&title_id)"));
        assert!(handler.contains("tokio::task::spawn_blocking"));
        assert!(handler.contains("build_og_png_bytes("));
        assert!(handler.contains("tokio::time::timeout"));
        assert!(!handler.contains("ImageBuffer::from_pixel"));
    }

    #[test]
    fn render_json_ld_escapes_script_end_tags() {
        let nonce = CspNonce("testnonce".to_string());
        let html = render_json_ld(
            "</script><script>alert(1)</script>",
            "description",
            "https://hashavatar.app/",
            &nonce,
        );

        assert!(html.contains(r#"<\/script><script>alert(1)<\/script>"#));
        assert!(!html.contains("</script><script>alert(1)</script>"));
    }

    #[test]
    fn script_json_escapes_javascript_line_separators() {
        let escaped = json_script_string("line\u{2028}paragraph\u{2029}end", "fallback");

        assert_eq!(escaped, r#""line\u2028paragraph\u2029end""#);
    }

    #[test]
    fn escape_html_attribute_handles_single_quotes() {
        assert_eq!(
            escape_html_attribute(r#"'"><tag>&"#),
            "&#39;&quot;&gt;&lt;tag&gt;&amp;"
        );
    }

    #[tokio::test]
    async fn avatar_aliases_redirect_before_rendering() {
        let state = test_state();
        let app = app_router(state.clone());
        let _busy = state
            .render_slots
            .try_acquire_many(RENDER_BUDGET as u32)
            .unwrap();
        let canonical = default_avatar_url();
        for path in [
            AVATAR_ENDPOINT,
            "/v1/avatar.webp?id=cat%40hashavatar.app&style_version=v2-alpha5",
            "/v1/avatar.webp?kind=CAT&id=%20cat@hashavatar.app%20&tenant=public",
            "/v1/avatar.webp?format=WEBP&size=0256&algorithm=SHA512",
            "/v1/avatar?id=cat%40hashavatar.app",
            "/avatar/CAT/%20cat%40hashavatar.app%20/WEBP",
        ] {
            for method in ["GET", "HEAD"] {
                let response = request_image(&app, method, path, Some("*")).await;
                assert_eq!(
                    response.status(),
                    StatusCode::PERMANENT_REDIRECT,
                    "{method} {path}"
                );
                let headers = response.headers();
                assert_eq!(headers[header::LOCATION], canonical);
                assert_eq!(headers[header::CACHE_CONTROL], "no-store, max-age=0");
                assert_eq!(headers["cross-origin-resource-policy"], "cross-origin");
                assert!(!headers.contains_key(header::ETAG));
                assert!(!headers.contains_key("cloudflare-cdn-cache-control"));
                assert!(response_text(response).await.is_empty());
            }
        }
        assert_eq!(state.metrics.snapshot().avatar_rendered_total, 0);
    }

    #[tokio::test]
    async fn canonical_avatar_preserves_identity_namespace_and_effective_style() {
        let app = app_router(test_state());
        for alias in [
            "/v1/avatar.webp?id=%20User%2b+%E6%9D%B1%E4%BA%AC%26%3D%23%20&tenant=Team_1&style_version=Brand-2&kind=Wizard&background=STARRY&accessory=HAT&color=gold&expression=happy&shape=circle&size=384",
            "/v1/avatar?id=layer-free&kind=planet&expression=happy&accessory=glasses",
        ] {
            let parse = |path: &str| {
                let Query(query) =
                    Query::<AvatarQuery>::try_from_uri(&path.parse().unwrap()).unwrap();
                AvatarRequest::from_query(query).unwrap()
            };
            let original = parse(alias);
            let response = get_image(&app, alias, None).await;
            assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
            let destination = response.headers()[header::LOCATION].to_str().unwrap();
            let normalized = parse(destination);
            assert_eq!(destination, normalized.canonical_url());
            assert_eq!(normalized.identity, original.identity);
            assert_eq!(normalized.namespace_tenant, original.namespace_tenant);
            assert_eq!(normalized.namespace_style, original.namespace_style);
            assert_eq!(normalized.size, original.size);
            assert_eq!(normalized.accessory, original.effective_accessory());
            assert_eq!(normalized.expression, original.effective_expression());
            let image = get_image(&app, destination, None).await;
            assert_eq!(image.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(image.into_body(), 1 << 20)
                .await
                .unwrap();
            assert_eq!(
                bytes.as_ref(),
                build_avatar_asset(&original).unwrap().bytes()
            );
        }
    }

    #[tokio::test]
    async fn open_graph_aliases_redirect_to_one_renderable_url() {
        let state = test_state();
        let app = app_router(state.clone());
        let busy = state
            .render_slots
            .try_acquire_many(RENDER_BUDGET as u32)
            .unwrap();
        let canonical = "/og.png?id=demo-42&tenant=Team_1&kind=wizard&style_version=Brand-2";
        for method in ["GET", "HEAD"] {
            let response = request_image(
                &app,
                method,
                "/og.png?kind=Wizard&style_version=Brand-2&tenant=Team_1&id=+demo-42+",
                None,
            )
            .await;
            assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
            assert_eq!(response.headers()[header::LOCATION], canonical);
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "no-store, max-age=0"
            );
        }
        drop(busy);
        let image = get_image(&app, canonical, None).await;
        assert_eq!(image.status(), StatusCode::OK);
        assert_eq!(image.headers()[header::CONTENT_TYPE], "image/png");
    }

    #[tokio::test]
    async fn canonical_avatar_is_cacheable_and_supports_head() {
        let app = app_router(test_state());
        let canonical = default_avatar_url();
        let response = get_image(&app, &canonical, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers[header::CONTENT_TYPE], "image/webp");
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "public, max-age=86400, s-maxage=31536000, immutable"
        );
        for name in ["cdn-cache-control", "cloudflare-cdn-cache-control"] {
            assert_eq!(headers[name], "public, max-age=31536000, immutable");
        }
        assert_eq!(headers["cross-origin-resource-policy"], "cross-origin");
        assert!(!headers.contains_key(header::SET_COOKIE));
        let tag = headers[header::ETAG].clone();
        let body = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        assert_eq!(tag, etag_for(&body));
        let head = request_image(&app, "HEAD", &canonical, None).await;
        assert_eq!(head.status(), StatusCode::OK);
        assert_eq!(head.headers()[header::ETAG], tag);
        assert!(response_text(head).await.is_empty());
    }

    #[tokio::test]
    async fn avatar_revalidation_matches_only_the_current_representation() {
        let app = app_router(test_state());
        let canonical = default_avatar_url();
        let response = get_image(&app, &canonical, None).await;
        let tag = response.headers()[header::ETAG].to_str().unwrap();
        let list = format!("\"unrelated\", W/{tag}");
        for validator in [tag, &list, "*"] {
            let cached = get_image(&app, &canonical, Some(validator)).await;
            assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
            for name in [
                header::ETAG,
                header::CACHE_CONTROL,
                HeaderName::cdn_cache_control(),
                HeaderName::cloudflare_cache_control(),
            ] {
                assert_eq!(cached.headers()[&name], response.headers()[&name]);
            }
            assert!(response_text(cached).await.is_empty());
        }
        let changed = get_image(&app, &avatar_url_at_size(128), Some(tag)).await;
        assert_eq!(changed.status(), StatusCode::OK);
        assert_ne!(changed.headers()[header::ETAG], tag);
    }

    #[tokio::test]
    async fn retired_routes_and_invalid_images_are_not_cached_or_rendered() {
        let state = test_state();
        let app = app_router(state.clone());
        for (path, status) in [
            ("/v1/avatar/link", StatusCode::NOT_FOUND),
            ("/v1/avatar?persist=true", StatusCode::BAD_REQUEST),
            ("/v1/avatar.webp?redirect=true", StatusCode::BAD_REQUEST),
            ("/v1/avatar?persist=false", StatusCode::BAD_REQUEST),
            ("/v1/avatar.webp?size=64&size=128", StatusCode::BAD_REQUEST),
            ("/v1/avatar.webp?size=bad", StatusCode::BAD_REQUEST),
            ("/v1/avatar.webp?size=1", StatusCode::BAD_REQUEST),
        ] {
            let response = get_image(&app, path, None).await;
            assert_eq!(response.status(), status, "{path}");
            let headers = response.headers();
            assert_eq!(headers[header::CACHE_CONTROL], "no-store, max-age=0");
            assert!(!headers.contains_key("cloudflare-cdn-cache-control"));
            assert!(!headers.contains_key(header::LOCATION));
        }
        assert_eq!(state.metrics.snapshot().avatar_rendered_total, 0);
    }

    #[tokio::test]
    async fn unsupported_image_options_get_static_errors() {
        let state = test_state();
        let app = app_router(state.clone());
        for (path, message) in [
            ("/v1/avatar?id=example&extra=1", "invalid avatar query"),
            ("/v1/avatar.webp?extra=1", "invalid avatar query"),
            (
                "/avatar/cat/example/webp?extra=1",
                "avatar path does not accept query parameters",
            ),
            ("/og.png?extra=1", "invalid Open Graph image query"),
        ] {
            let response = get_image(&app, path, None).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "no-store, max-age=0"
            );
            assert_eq!(response_text(response).await, message);
        }
        assert_eq!(state.metrics.snapshot().avatar_rendered_total, 0);
    }

    async fn leave_one_request(state: &AppState, route: RateLimitRoute) {
        let headers = HeaderMap::new();
        for _ in 1..route.limit() {
            enforce_limits(state, &headers, IpAddr::from([127, 0, 0, 1]), route)
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn public_avatar_aliases_share_one_rate_limit() {
        let state = test_state();
        leave_one_request(&state, RateLimitRoute::Avatar).await;
        let app = app_router(state);
        assert_eq!(
            get_image(&app, &default_avatar_url(), None).await.status(),
            StatusCode::OK
        );
        for path in [AVATAR_ENDPOINT, "/v1/avatar", "/avatar/cat/example/webp"] {
            let response = get_image(&app, path, None).await;
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "no-store, max-age=0"
            );
        }
        assert_eq!(
            get_image(&app, "/og.png?id=demo-42&tenant=public&kind=cat", None)
                .await
                .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn forwarded_visitors_have_independent_image_quotas() {
        let state = AppState {
            trusted_proxies: TrustedProxies::parse("10.89.42.10").unwrap(),
            rate_limiter: RateLimiter::default(),
            ..test_state()
        };
        let route = RateLimitRoute::Avatar;
        let key = rate_limit_key(route, "192.168.10.31");
        for _ in 1..route.limit() {
            state
                .rate_limiter
                .check(key.clone(), route.limit())
                .await
                .unwrap();
        }
        let app = app_router(state);
        for (method, client, status) in [
            ("HEAD", "192.168.10.31", StatusCode::OK),
            ("GET", "192.168.10.31", StatusCode::TOO_MANY_REQUESTS),
            ("GET", "192.168.10.32", StatusCode::OK),
            ("HEAD", "192.168.10.31", StatusCode::TOO_MANY_REQUESTS),
        ] {
            let request = Request::builder()
                .uri(default_avatar_url())
                .method(method)
                .extension(ConnectInfo(SocketAddr::from(([10, 89, 42, 10], 8080))))
                .header("x-forwarded-for", client)
                .header("x-real-ip", client)
                .body(axum::body::Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{method} {client}");
        }
    }

    #[tokio::test]
    async fn image_rate_limits_run_before_extraction_and_validation() {
        for (route, invalid, valid) in [
            (
                RateLimitRoute::Avatar,
                "/v1/avatar.webp?size=bad",
                AVATAR_ENDPOINT,
            ),
            (RateLimitRoute::Avatar, "/v1/avatar?size=1", AVATAR_ENDPOINT),
            (
                RateLimitRoute::Avatar,
                "/avatar/cat/%FF/webp",
                AVATAR_ENDPOINT,
            ),
            (
                RateLimitRoute::Avatar,
                "/avatar/cat/example/png",
                AVATAR_ENDPOINT,
            ),
            (RateLimitRoute::OgImage, "/og.png?id=a&id=b", "/og.png"),
            (RateLimitRoute::OgImage, "/og.png?tenant=.", "/og.png"),
        ] {
            let state = test_state();
            leave_one_request(&state, route).await;
            let app = app_router(state.clone());
            assert_eq!(
                get_image(&app, invalid, None).await.status(),
                StatusCode::BAD_REQUEST,
                "{invalid}"
            );
            for path in [valid, invalid] {
                let response = get_image(&app, path, None).await;
                assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS, "{path}");
                assert!(response.headers().contains_key(header::RETRY_AFTER));
                assert_eq!(
                    response.headers()[header::CACHE_CONTROL],
                    "no-store, max-age=0"
                );
            }
            assert_eq!(state.metrics.snapshot().avatar_rendered_total, 0);
        }
    }

    #[test]
    fn etag_uses_full_sha256_digest() {
        let identity = AvatarIdentity::new("etag@example.com").expect("valid identity");
        let prepared = HashavatarRequest::builder(identity)
            .prepare()
            .expect("request should prepare");
        let asset = encode(&prepared, AvatarOutputFormat::WebP).expect("webp should encode");
        let etag = etag_for(asset.bytes());
        let raw = etag.trim_matches('"');

        assert_eq!(etag.len(), 66);
        assert_eq!(raw.len(), 64);
        assert!(raw.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn client_ip_ignores_forwarded_headers_from_untrusted_peers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.99"));

        let peer_ip = IpAddr::from([198, 51, 100, 10]);
        let trusted_proxies = TrustedProxies::default();

        assert_eq!(
            client_ip(&headers, peer_ip, &trusted_proxies),
            "198.51.100.10"
        );
    }

    #[test]
    fn ipv4_mapped_addresses_are_canonicalized_for_rate_limits() {
        let mapped_peer = "::ffff:198.51.100.10"
            .parse::<IpAddr>()
            .expect("mapped peer");
        let mapped_proxy = "::ffff:10.89.42.10"
            .parse::<IpAddr>()
            .expect("mapped proxy");
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("::ffff:8.8.8.8, ::ffff:10.89.42.10"),
        );
        let trusted_proxies = TrustedProxies::parse("10.89.42.0/24").expect("trusted proxy CIDR");

        assert_eq!(normalize_ip(mapped_peer).to_string(), "198.51.100.10");
        assert!(trusted_proxies.contains(mapped_proxy));
        assert_eq!(
            client_ip(&headers, mapped_proxy, &trusted_proxies),
            "8.8.8.8"
        );
        assert_eq!(
            client_ip(&HeaderMap::new(), mapped_peer, &TrustedProxies::default()),
            "198.51.100.10"
        );
    }

    #[test]
    fn ipv6_rate_limits_are_aggregated_to_prefix_64() {
        let first = "2001:4860:4860:1234::1"
            .parse::<IpAddr>()
            .expect("first IPv6 address");
        let second = "2001:4860:4860:1234:ffff::2"
            .parse::<IpAddr>()
            .expect("second IPv6 address");
        let other_prefix = "2001:4860:4860:5678::1"
            .parse::<IpAddr>()
            .expect("other IPv6 prefix");

        assert_eq!(rate_limit_ip_identity(first), "2001:4860:4860:1234::/64");
        assert_eq!(
            rate_limit_ip_identity(first),
            rate_limit_ip_identity(second)
        );
        assert_ne!(
            rate_limit_ip_identity(first),
            rate_limit_ip_identity(other_prefix)
        );
        assert_eq!(
            rate_limit_ip_identity("::1".parse().expect("loopback")),
            "::1"
        );
    }

    #[test]
    fn client_ip_honors_forwarded_headers_from_trusted_proxies() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("8.8.8.8, 10.89.42.10"),
        );

        let peer_ip = IpAddr::from([10, 89, 42, 10]);
        let trusted_proxies = TrustedProxies::parse("10.89.42.0/24").expect("trusted proxy CIDR");

        assert_eq!(client_ip(&headers, peer_ip, &trusted_proxies), "8.8.8.8");
    }

    #[test]
    fn client_ip_uses_rightmost_untrusted_forwarded_ip() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("192.0.2.123, 8.8.8.8, 10.89.42.10"),
        );

        let peer_ip = IpAddr::from([10, 89, 42, 10]);
        let trusted_proxies = TrustedProxies::parse("10.89.42.0/24").expect("trusted proxy CIDR");

        assert_eq!(client_ip(&headers, peer_ip, &trusted_proxies), "8.8.8.8");
    }

    #[test]
    fn client_ip_stops_at_private_or_malformed_hops_across_header_lines() {
        let peer = IpAddr::from([10, 89, 42, 10]);
        let trusted = TrustedProxies::parse("10.89.42.0/24").unwrap();
        for (chain, expected) in [
            ("192.168.10.1, 10.89.42.2", "192.168.10.1"),
            ("::ffff:172.16.0.5", "172.16.0.5"),
            ("fd00:1:2:3::7", "fd00:1:2:3::/64"),
            ("invalid, 10.89.42.2", "10.89.42.10"),
            ("8.8.8.8, , 10.89.42.2", "10.89.42.10"),
            ("10.89.42.2", "8.8.8.8"),
            ("1.1.1.1, 10.89.42.2", "1.1.1.1"),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("cf-connecting-ip", HeaderValue::from_static("8.8.4.4"));
            headers.insert("x-real-ip", HeaderValue::from_static("8.8.4.4"));
            headers.append("x-forwarded-for", HeaderValue::from_static("8.8.8.8"));
            headers.append("x-forwarded-for", HeaderValue::from_static(chain));
            assert_eq!(client_ip(&headers, peer, &trusted), expected, "{chain}");
        }
    }

    #[test]
    fn client_ip_rejects_reserved_forwarded_addresses_from_trusted_proxies() {
        let trusted_proxies = TrustedProxies::parse("10.89.42.0/24").expect("trusted proxy CIDR");
        let peer_ip = IpAddr::from([10, 89, 42, 10]);

        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_static("127.0.0.1"));
        headers.insert("x-real-ip", HeaderValue::from_static("10.0.0.1"));
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("192.168.1.10, 203.0.113.99, 10.89.42.10"),
        );

        assert_eq!(
            client_ip(&headers, peer_ip, &trusted_proxies),
            "10.89.42.10"
        );
    }

    #[test]
    fn client_ip_falls_back_to_peer_when_trusted_header_is_invalid() {
        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_static("not an ip"));

        let peer_ip = IpAddr::from([10, 89, 42, 10]);
        let trusted_proxies = TrustedProxies::parse("10.89.42.0/24").expect("trusted proxy CIDR");

        assert_eq!(
            client_ip(&headers, peer_ip, &trusted_proxies),
            "10.89.42.10"
        );
    }

    #[test]
    fn invalid_algorithm_error_does_not_reflect_input() {
        let reflected = "sha512<script>alert(1)</script>";
        let error = AvatarRequest::from_query(AvatarQuery {
            algorithm: Some(reflected.to_string()),
            id: Some(DEFAULT_ID.to_string()),
            kind: None,
            background: None,
            accessory: None,
            color: None,
            expression: None,
            shape: None,
            format: None,
            size: None,
            tenant: None,
            style_version: None,
        })
        .expect_err("invalid algorithm should be rejected");

        assert_eq!(error, INVALID_HASH_ALGORITHM_MESSAGE);
        assert!(!error.contains(reflected));
        assert!(!error.contains("<script>"));
    }

    #[tokio::test]
    async fn og_namespace_error_does_not_reflect_input() {
        let reflected = "public<script>alert(1)</script>";
        let state = test_state();
        let response = og_png(
            State(state),
            Uri::from_static("/og.png"),
            Ok(Query(OgQuery {
                id: Some(DEFAULT_ID.to_string()),
                tenant: Some(reflected.to_string()),
                style_version: Some(DEFAULT_NAMESPACE_STYLE.to_string()),
                kind: None,
            })),
        )
        .await;

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = response_text(response).await;

        assert_eq!(body, INVALID_NAMESPACE_MESSAGE);
        assert!(!body.contains(reflected));
        assert!(!body.contains("<script>"));
    }

    #[tokio::test]
    async fn og_png_rejects_oversized_identity_before_rendering() {
        let state = test_state();
        let response = og_png(
            State(state),
            Uri::from_static("/og.png"),
            Ok(Query(OgQuery {
                id: Some("x".repeat(MAX_ID_BYTES + 1)),
                tenant: None,
                style_version: None,
                kind: None,
            })),
        )
        .await;

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = response_text(response).await;
        assert!(body.contains("identity must be at most"));
    }

    #[test]
    fn avatar_request_debug_redacts_identity() {
        let mut request = test_avatar_request(AvatarRequestFormat::Webp);
        request.identity = "user@example.com".to_string();

        let debug = format!("{request:?}");

        assert!(debug.contains("identity: \"[redacted]\""));
        assert!(!debug.contains("user@example.com"));
    }

    #[test]
    fn draw_circle_uses_wide_arithmetic_for_large_radius() {
        assert!(is_inside_circle(46_341, 0, 46_341));
        assert!(is_inside_circle(46_341, 46_341, 65_537));
        assert!(!is_inside_circle(46_341, 46_341, 46_341));
        assert!(!is_inside_circle(0, 0, -1));
    }

    #[test]
    fn drawing_helpers_saturate_out_of_bounds_coordinates() {
        let mut image = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));

        draw_rect(
            &mut image,
            u32::MAX,
            u32::MAX,
            u32::MAX,
            u32::MAX,
            Rgba([255, 255, 255, 255]),
        );
        draw_circle(
            &mut image,
            i32::MAX,
            i32::MAX,
            1,
            Rgba([255, 255, 255, 255]),
        );

        assert!(image.pixels().all(|pixel| *pixel == Rgba([0, 0, 0, 0])));
    }

    #[test]
    fn overlay_reports_out_of_bounds_composition() {
        let mut canvas = RgbaImage::from_pixel(16, 16, Rgba([0, 0, 0, 0]));
        let avatar = RgbaImage::from_pixel(8, 8, Rgba([255, 255, 255, 255]));

        assert!(overlay(&mut canvas, &avatar, 4, 4).is_ok());
        assert!(overlay(&mut canvas, &avatar, 12, 12).is_err());
    }

    #[tokio::test]
    async fn internal_error_does_not_expose_details() {
        let response = internal_error("renderer hashavatar-private in eu-north-1 failed");

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);

        let body = response_text(response).await;

        assert_eq!(body, INTERNAL_ERROR_MESSAGE);
        assert!(!body.contains("hashavatar-private"));
        assert!(!body.contains("eu-north-1"));
    }

    #[test]
    fn build_avatar_asset_renders_webp_with_hashavatar() {
        let request = test_avatar_request(AvatarRequestFormat::Webp);
        let asset = build_avatar_asset(&request).expect("webp avatar should render");

        assert_eq!(asset.metadata().media_type(), "image/webp");
        assert!(asset.bytes().starts_with(b"RIFF"));
    }

    #[test]
    fn website_adapter_renders_complete_catalog() {
        for kind in AvatarKind::ALL {
            let mut request = test_avatar_request(AvatarRequestFormat::Webp);
            request.identity = format!("{}@hashavatar.app", kind.as_str());
            request.kind = kind;
            request.size = MIN_SIZE;

            let asset = build_avatar_asset(&request).unwrap_or_else(|error| {
                panic!(
                    "{} should render through the website: {error}",
                    kind.as_str()
                )
            });
            assert!(asset.bytes().starts_with(b"RIFF"));
        }

        for background in AvatarBackground::ALL {
            let mut request = test_avatar_request(AvatarRequestFormat::Webp);
            request.background = background;
            request.size = MIN_SIZE;

            let asset = build_avatar_asset(&request).unwrap_or_else(|error| {
                panic!(
                    "{} should render through the website: {error}",
                    background.as_str()
                )
            });
            assert!(asset.bytes().starts_with(b"RIFF"));
        }
    }

    #[test]
    fn website_adapter_accepts_all_style_names() {
        for kind in AvatarKind::ALL {
            assert_eq!(AvatarKind::from_avatar_name(kind.as_str()), Some(kind));
        }
        for background in AvatarBackground::ALL {
            assert_eq!(
                AvatarBackground::from_avatar_name(background.as_str()),
                Some(background)
            );
        }
        for accessory in AvatarAccessory::ALL {
            assert_eq!(
                parse_accessory_name(accessory.as_str()),
                Some(Some(accessory))
            );
        }
        assert_eq!(parse_accessory_name("none"), Some(None));
        for color in AvatarColor::ALL {
            assert_eq!(AvatarColor::from_avatar_name(color.as_str()), Some(color));
        }
        for expression in AvatarExpression::ALL {
            assert_eq!(
                AvatarExpression::from_avatar_name(expression.as_str()),
                Some(expression)
            );
        }
        for shape in AvatarShape::ALL {
            assert_eq!(AvatarShape::from_avatar_name(shape.as_str()), Some(shape));
        }
    }

    #[test]
    fn prepared_avatar_reports_bounded_resource_budget() {
        let request = test_avatar_request(AvatarRequestFormat::Webp);
        let prepared = prepare_avatar_request(&request).expect("request should prepare");
        let budget = prepared.resource_budget();
        let expected_surface_bytes = request.size as usize * request.size as usize * 4;

        assert_eq!(budget.scene_report(), prepared.scene_report());
        assert_eq!(budget.canonical_rgba_bytes(), expected_surface_bytes);
        assert!(budget.estimated_pixel_tests() > 0);

        let encoded = encode(&prepared, AvatarOutputFormat::WebP).expect("webp should encode");
        let format_budget = encoded.metadata().resource_budget();
        assert_eq!(format_budget.canonical_rgba_bytes(), expected_surface_bytes);
        assert_eq!(format_budget.hashavatar_scratch_bytes(), 0);
        assert!(!format_budget.codec_scratch_is_bounded());
    }

    #[test]
    fn cache_key_hashes_identity_boundaries() {
        let mut request = test_avatar_request(AvatarRequestFormat::Webp);
        request.identity = "user:cat:themed:webp".to_string();
        let asset = build_avatar_asset(&request).expect("avatar should render");
        let mut other_request = request.clone();
        other_request.identity = "another-user:cat:themed:webp".to_string();
        let other_asset = build_avatar_asset(&other_request).expect("avatar should render");

        let cache_key = asset.metadata().semantic_key().to_hex();
        assert_eq!(cache_key.len(), 64);
        assert!(cache_key.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(!cache_key.contains("user:cat:themed:webp"));
        assert_ne!(
            asset.metadata().semantic_key(),
            other_asset.metadata().semantic_key()
        );
    }

    #[test]
    fn avatar_request_rejects_non_sha512_algorithm() {
        let error = AvatarRequest::from_query(AvatarQuery {
            algorithm: Some("blake3".to_string()),
            id: Some(DEFAULT_ID.to_string()),
            kind: None,
            background: None,
            accessory: None,
            color: None,
            expression: None,
            shape: None,
            format: None,
            size: None,
            tenant: None,
            style_version: None,
        })
        .expect_err("non-sha512 algorithm should be rejected");

        assert_eq!(error, INVALID_HASH_ALGORITHM_MESSAGE);
    }

    #[test]
    fn avatar_request_rejects_non_webp_format() {
        let error = AvatarRequest::from_query(AvatarQuery {
            algorithm: None,
            id: Some(DEFAULT_ID.to_string()),
            kind: None,
            background: None,
            accessory: None,
            color: None,
            expression: None,
            shape: None,
            format: Some("svg".to_string()),
            size: None,
            tenant: None,
            style_version: None,
        })
        .expect_err("non-webp format should be rejected");

        assert_eq!(error, INVALID_AVATAR_FORMAT_MESSAGE);
    }

    #[test]
    fn avatar_request_rejects_unknown_style_values() {
        assert_eq!(
            parse_avatar_option(
                Some("not-a-kind"),
                AvatarKind::Cat,
                INVALID_AVATAR_KIND_MESSAGE
            )
            .expect_err("unknown kind"),
            INVALID_AVATAR_KIND_MESSAGE
        );
        assert_eq!(
            parse_avatar_option(
                Some("not-a-background"),
                AvatarBackground::Themed,
                INVALID_AVATAR_BACKGROUND_MESSAGE,
            )
            .expect_err("unknown background"),
            INVALID_AVATAR_BACKGROUND_MESSAGE
        );
        assert_eq!(
            parse_accessory_option(Some("not-an-accessory"), DEFAULT_ACCESSORY)
                .expect_err("unknown accessory"),
            INVALID_AVATAR_ACCESSORY_MESSAGE
        );
        assert_eq!(
            parse_avatar_option(
                Some("not-a-color"),
                DEFAULT_COLOR,
                INVALID_AVATAR_COLOR_MESSAGE,
            )
            .expect_err("unknown color"),
            INVALID_AVATAR_COLOR_MESSAGE
        );
        assert_eq!(
            parse_avatar_option(
                Some("not-an-expression"),
                DEFAULT_EXPRESSION,
                INVALID_AVATAR_EXPRESSION_MESSAGE,
            )
            .expect_err("unknown expression"),
            INVALID_AVATAR_EXPRESSION_MESSAGE
        );
        assert_eq!(
            parse_avatar_option(
                Some("not-a-shape"),
                DEFAULT_SHAPE,
                INVALID_AVATAR_SHAPE_MESSAGE,
            )
            .expect_err("unknown shape"),
            INVALID_AVATAR_SHAPE_MESSAGE
        );
        assert_eq!(
            parse_avatar_option(Some(""), AvatarKind::Cat, INVALID_AVATAR_KIND_MESSAGE),
            Ok(AvatarKind::Cat)
        );
    }

    #[test]
    fn avatar_request_rejects_invalid_size_before_rendering() {
        let error = AvatarRequest::from_query(AvatarQuery {
            algorithm: None,
            id: Some(DEFAULT_ID.to_string()),
            kind: None,
            background: None,
            accessory: None,
            color: None,
            expression: None,
            shape: None,
            format: None,
            size: Some(MAX_SIZE + 1),
            tenant: None,
            style_version: None,
        })
        .expect_err("oversized request should be rejected during request validation");

        assert_eq!(
            error,
            format!("size must be between {MIN_SIZE} and {MAX_SIZE}")
        );
    }

    #[test]
    fn build_avatar_asset_supports_explicit_style_layers() {
        let base = test_avatar_request(AvatarRequestFormat::Webp);
        let base_asset = build_avatar_asset(&base).expect("base avatar should render");

        let mut request = base;
        request.accessory = Some(AvatarAccessory::Glasses);
        request.color = AvatarColor::Gold;
        request.expression = AvatarExpression::Happy;
        request.shape = AvatarShape::Circle;

        let styled_asset = build_avatar_asset(&request).expect("styled avatar should render");

        assert_eq!(styled_asset.metadata().media_type(), "image/webp");
        assert_ne!(
            base_asset.metadata().semantic_key(),
            styled_asset.metadata().semantic_key()
        );
        assert_ne!(base_asset.bytes(), styled_asset.bytes());
    }

    #[test]
    fn build_avatar_asset_normalizes_conflicting_layers() {
        let mut request = test_avatar_request(AvatarRequestFormat::Webp);
        request.kind = AvatarKind::Wizard;
        request.background = AvatarBackground::Starry;
        request.accessory = Some(AvatarAccessory::Glasses);
        request.expression = AvatarExpression::Cool;

        let asset = build_avatar_asset(&request)
            .expect("the demo should normalize conflicting explicit layers");

        assert_eq!(asset.metadata().media_type(), "image/webp");
        assert!(asset.bytes().starts_with(b"RIFF"));
    }

    #[test]
    fn build_avatar_asset_normalizes_unsupported_accessory_layers() {
        let mut unsupported = test_avatar_request(AvatarRequestFormat::Webp);
        unsupported.kind = AvatarKind::CoffeeCup;
        unsupported.accessory = Some(AvatarAccessory::Glasses);
        unsupported.color = AvatarColor::Gold;
        unsupported.expression = AvatarExpression::Happy;
        unsupported.shape = AvatarShape::Circle;

        let mut normalized = unsupported.clone();
        normalized.accessory = DEFAULT_ACCESSORY;
        normalized.expression = DEFAULT_EXPRESSION;

        let unsupported_asset =
            build_avatar_asset(&unsupported).expect("unsupported style avatar should render");
        let normalized_asset =
            build_avatar_asset(&normalized).expect("normalized style avatar should render");

        assert_eq!(
            unsupported_asset.metadata().semantic_key(),
            normalized_asset.metadata().semantic_key()
        );
        assert_eq!(unsupported_asset.bytes(), normalized_asset.bytes());
    }

    #[test]
    fn build_avatar_asset_rejects_oversized_namespace() {
        let mut request = test_avatar_request(AvatarRequestFormat::Webp);
        request.namespace_tenant = "x".repeat(MAX_NAMESPACE_COMPONENT_BYTES + 1);

        let error = match build_avatar_asset(&request) {
            Ok(_) => panic!("oversized tenant should be rejected"),
            Err(error) => error,
        };

        assert!(error.contains("tenant must be 1-64 ASCII"));
    }

    #[test]
    fn build_avatar_asset_rejects_path_like_namespace() {
        let mut request = test_avatar_request(AvatarRequestFormat::Webp);
        request.namespace_tenant = "../admin".to_string();

        let error = match build_avatar_asset(&request) {
            Ok(_) => panic!("path-like tenant should be rejected"),
            Err(error) => error,
        };

        assert!(error.contains("tenant must be 1-64 ASCII"));
    }

    #[test]
    fn build_avatar_asset_rejects_oversized_identity() {
        let mut request = test_avatar_request(AvatarRequestFormat::Webp);
        request.identity = "x".repeat(MAX_ID_BYTES + 1);

        let error = match build_avatar_asset(&request) {
            Ok(_) => panic!("oversized identity should be rejected"),
            Err(error) => error,
        };

        assert!(error.contains("identity must be at most 512 bytes"));
    }

    #[test]
    fn build_avatar_asset_allows_email_identity() {
        let mut request = test_avatar_request(AvatarRequestFormat::Webp);
        request.identity = "person@example.com".to_string();

        let asset = build_avatar_asset(&request).expect("email-shaped identity should render");

        assert_eq!(asset.metadata().media_type(), "image/webp");
    }

    #[test]
    fn build_avatar_asset_allows_reported_identity_inputs() {
        for identity in [
            "dsdssLOLhield@hashavatar.appdsdssdasas",
            "asjkjhsajkashjL\u{00d6}OLALALALAL",
        ] {
            let mut request = test_avatar_request(AvatarRequestFormat::Webp);
            request.identity = identity.to_string();

            let asset = build_avatar_asset(&request).expect("reported identity should render");

            assert_eq!(asset.metadata().media_type(), "image/webp");
        }
    }
}
