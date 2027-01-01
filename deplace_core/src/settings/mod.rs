use enumset::EnumSet;
use enumset::EnumSetType;
use enumset::enum_set;
use macros::{EnumConstVec, EnumVariants};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

mod definition;
mod update;

pub use definition::MatrixSettingField;
pub use definition::Settings;

/// Trait to provide presets for EnumSet values.
pub trait EnumSetPresets: EnumSetType + 'static {
    /// Returns a list of presets for the value, `(section name, section description, value)`.
    const SECTIONS: &[(&'static str, &'static str, EnumSet<Self>)];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SettingsSection {
    #[default]
    Profile,
    General,
    Appearance,
    Audio,
    Chats,
    Storage,
    Updates,
}

impl SettingsSection {
    pub fn id(&self) -> &'static str {
        match self {
            SettingsSection::Profile => "profile",
            SettingsSection::General => "general",
            SettingsSection::Appearance => "appearance",
            SettingsSection::Audio => "audio",
            SettingsSection::Chats => "chats",
            SettingsSection::Storage => "storage",
            SettingsSection::Updates => "updates",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            SettingsSection::Profile => "Profile",
            SettingsSection::General => "General",
            SettingsSection::Appearance => "Appearance",
            SettingsSection::Audio => "Audio",
            SettingsSection::Chats => "Chats",
            SettingsSection::Storage => "Storage",
            SettingsSection::Updates => "Updates",
        }
    }
}

pub trait EnumVariants: Sized + Serialize + DeserializeOwned {
    fn all_variants() -> impl Iterator<Item = (Self, &'static str)>;
}

impl EnumVariants for chrono_tz::Tz {
    fn all_variants() -> impl Iterator<Item = (Self, &'static str)> {
        chrono_tz::TZ_VARIANTS.iter().map(|tz| (*tz, tz.name()))
    }
}

pub trait EnumShortName: Sized + EnumVariants + Copy {
    fn short_name(&self) -> &'static str;
    fn all_short_names() -> impl Iterator<Item = (Self, &'static str)> {
        Self::all_variants().map(|(variant, _)| (variant, variant.short_name()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, EnumVariants)]
pub enum HourFormat {
    #[serde(rename = "12-hour")]
    TwelveHour,
    #[serde(rename = "24-hour")]
    TwentyFourHour,
}

impl EnumShortName for HourFormat {
    fn short_name(&self) -> &'static str {
        match self {
            HourFormat::TwelveHour => "12h",
            HourFormat::TwentyFourHour => "24h",
        }
    }
}

impl HourFormat {
    pub fn date_format(&self) -> &str {
        match self {
            HourFormat::TwelveHour => "%I:%M %p",
            HourFormat::TwentyFourHour => "%H:%M",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, EnumVariants)]
pub enum DateFormat {
    #[serde(rename = "DD/MM/YYYY")]
    DayMonthYear,
    #[serde(rename = "MM/DD/YYYY")]
    MonthDayYear,
    #[serde(rename = "YYYY/MM/DD")]
    YearMonthDay,
}

impl DateFormat {
    pub fn date_format(&self) -> &str {
        match self {
            DateFormat::DayMonthYear => "%d/%m/%Y",
            DateFormat::MonthDayYear => "%m/%d/%Y",
            DateFormat::YearMonthDay => "%Y/%m/%d",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, EnumVariants)]
pub enum DayOfWeek {
    #[serde(rename = "Monday")]
    Monday,
    #[serde(rename = "Tuesday")]
    Tuesday,
    #[serde(rename = "Wednesday")]
    Wednesday,
    #[serde(rename = "Thursday")]
    Thursday,
    #[serde(rename = "Friday")]
    Friday,
    #[serde(rename = "Saturday")]
    Saturday,
    #[serde(rename = "Sunday")]
    Sunday,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, EnumVariants)]
pub enum DataSizeUnit {
    Bytes,
    Bits,
    Mibibytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, EnumVariants)]
pub enum BackgroundShader {
    #[serde(rename = "Tiles")]
    Tiles,
    #[serde(rename = "Solid grey")]
    SolidGrey,
    #[serde(rename = "Image")]
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, EnumVariants)]
pub enum NameDecoration {
    None,
    FirstLetter,
    Gradient,
    FullColor,
}

#[derive(Debug, Deserialize, Serialize, EnumVariants, EnumConstVec, Hash, EnumSetType)]
#[enumset(serialize_repr = "list")]
pub enum SystemMessageType {
    CallInvite,
    CallMember,
    MembershipChange,
    ProfileChange,
    PolicyRuleRoom,
    PolicyRuleServer,
    PolicyRuleUser,
    RoomAvatar,
    RoomCanonicalAlias,
    RoomCreate,
    RoomEncryption,
    RoomGuestAccess,
    RoomHistoryVisibility,
    RoomJoinRules,
    RoomName,
    RoomPinnedEvents,
    RoomPowerLevels,
    RoomServerAcl,
    RoomThirdPartyInvite,
    RoomTombstone,
    RoomTopic,
    SpaceChild,
    SpaceParent,
    Custom,
}

const DEFAULT_SYSTEM_MESSAGES: EnumSet<SystemMessageType> = enum_set!(
    SystemMessageType::MembershipChange
        | SystemMessageType::ProfileChange
        | SystemMessageType::RoomCreate
        | SystemMessageType::RoomEncryption
        | SystemMessageType::RoomPinnedEvents
        | SystemMessageType::SpaceChild
        | SystemMessageType::SpaceParent
        | SystemMessageType::Custom
);

pub const SYSTEM_MESSAGE_MODES: &[(&str, &str, EnumSet<SystemMessageType>)] = &[
    ("None", "Show no system messages", EnumSet::empty()),
    (
        "Discord",
        "Only show discord-like system messages",
        enum_set!(SystemMessageType::MembershipChange | SystemMessageType::RoomPinnedEvents),
    ),
    (
        "Default",
        "Default system messages",
        DEFAULT_SYSTEM_MESSAGES,
    ),
    ("Full", "Show all system messages", EnumSet::all()),
];

impl EnumSetPresets for SystemMessageType {
    const SECTIONS: &[(&'static str, &'static str, EnumSet<Self>)] = SYSTEM_MESSAGE_MODES;
}

const SETTINGS_TABLE: &str = "settings";
const CLOUD_TABLE: &str = "cloud";
pub const SETTINGS_FILE_NAME: &str = "settings.toml";
