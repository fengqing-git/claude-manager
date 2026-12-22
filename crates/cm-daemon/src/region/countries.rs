//! The time zones and the language of every country, for a proxy whose exit is known by its
//! country alone. The app has its own in `regionDefaults.ts`; a test compares the two.

/// Each country's time zones: the one most people there have, the others of tzdata's
/// `zone.tab`, then older names for them that Linux still has. Kosovo is not in `zone.tab`,
/// having no ISO code; services say `XK`.
const ZONES: &str = "\
AD Europe/Andorra
AE Asia/Dubai
AF Asia/Kabul
AG America/Antigua
AI America/Anguilla
AL Europe/Tirane
AM Asia/Yerevan
AO Africa/Luanda
AQ Antarctica/McMurdo Antarctica/Casey Antarctica/Davis Antarctica/DumontDUrville \
   Antarctica/Mawson Antarctica/Palmer Antarctica/Rothera Antarctica/Syowa Antarctica/Troll \
   Antarctica/Vostok
AR America/Argentina/Buenos_Aires America/Argentina/Cordoba America/Argentina/Salta \
   America/Argentina/Jujuy America/Argentina/Tucuman America/Argentina/Catamarca \
   America/Argentina/La_Rioja America/Argentina/San_Juan America/Argentina/Mendoza \
   America/Argentina/San_Luis America/Argentina/Rio_Gallegos America/Argentina/Ushuaia
AS Pacific/Pago_Pago Pacific/Samoa
AT Europe/Vienna
AU Australia/Sydney Australia/Lord_Howe Antarctica/Macquarie Australia/Hobart Australia/Melbourne \
   Australia/Broken_Hill Australia/Brisbane Australia/Lindeman Australia/Adelaide Australia/Darwin \
   Australia/Perth Australia/Eucla Australia/Yancowinna Australia/Canberra Australia/Currie
AW America/Aruba
AX Europe/Mariehamn
AZ Asia/Baku
BA Europe/Sarajevo
BB America/Barbados
BD Asia/Dhaka
BE Europe/Brussels
BF Africa/Ouagadougou
BG Europe/Sofia
BH Asia/Bahrain
BI Africa/Bujumbura
BJ Africa/Porto-Novo
BL America/St_Barthelemy
BM Atlantic/Bermuda
BN Asia/Brunei
BO America/La_Paz
BQ America/Kralendijk
BR America/Sao_Paulo America/Noronha America/Belem America/Fortaleza America/Recife \
   America/Araguaina America/Maceio America/Bahia America/Campo_Grande America/Cuiaba \
   America/Santarem America/Porto_Velho America/Boa_Vista America/Manaus America/Eirunepe \
   America/Rio_Branco America/Porto_Acre
BS America/Nassau
BT Asia/Thimphu
BW Africa/Gaborone
BY Europe/Minsk
BZ America/Belize
CA America/Toronto America/St_Johns America/Halifax America/Glace_Bay America/Moncton \
   America/Goose_Bay America/Blanc-Sablon America/Iqaluit America/Atikokan America/Winnipeg \
   America/Resolute America/Rankin_Inlet America/Regina America/Swift_Current America/Edmonton \
   America/Cambridge_Bay America/Inuvik America/Vancouver America/Creston America/Dawson_Creek \
   America/Fort_Nelson America/Whitehorse America/Dawson America/Montreal America/Nipigon \
   America/Thunder_Bay America/Pangnirtung America/Rainy_River America/Yellowknife \
   America/Coral_Harbour
CC Indian/Cocos
CD Africa/Kinshasa Africa/Lubumbashi
CF Africa/Bangui
CG Africa/Brazzaville
CH Europe/Zurich
CI Africa/Abidjan
CK Pacific/Rarotonga
CL America/Santiago America/Coyhaique America/Punta_Arenas Pacific/Easter
CM Africa/Douala
CN Asia/Shanghai Asia/Urumqi Asia/Chongqing Asia/Harbin Asia/Kashgar
CO America/Bogota
CR America/Costa_Rica
CU America/Havana
CV Atlantic/Cape_Verde
CW America/Curacao
CX Indian/Christmas
CY Asia/Nicosia Asia/Famagusta Europe/Nicosia
CZ Europe/Prague
DE Europe/Berlin Europe/Busingen
DJ Africa/Djibouti
DK Europe/Copenhagen
DM America/Dominica
DO America/Santo_Domingo
DZ Africa/Algiers
EC America/Guayaquil Pacific/Galapagos
EE Europe/Tallinn
EG Africa/Cairo
EH Africa/El_Aaiun
ER Africa/Asmara
ES Europe/Madrid Africa/Ceuta Atlantic/Canary
ET Africa/Addis_Ababa
FI Europe/Helsinki
FJ Pacific/Fiji
FK Atlantic/Stanley
FM Pacific/Chuuk Pacific/Pohnpei Pacific/Kosrae Pacific/Yap
FO Atlantic/Faroe
FR Europe/Paris
GA Africa/Libreville
GB Europe/London Europe/Belfast
GD America/Grenada
GE Asia/Tbilisi
GF America/Cayenne
GG Europe/Guernsey
GH Africa/Accra
GI Europe/Gibraltar
GL America/Nuuk America/Danmarkshavn America/Scoresbysund America/Thule
GM Africa/Banjul
GN Africa/Conakry
GP America/Guadeloupe
GQ Africa/Malabo
GR Europe/Athens
GS Atlantic/South_Georgia
GT America/Guatemala
GU Pacific/Guam
GW Africa/Bissau
GY America/Guyana
HK Asia/Hong_Kong
HN America/Tegucigalpa
HR Europe/Zagreb
HT America/Port-au-Prince
HU Europe/Budapest
ID Asia/Jakarta Asia/Pontianak Asia/Makassar Asia/Jayapura
IE Europe/Dublin
IL Asia/Jerusalem Asia/Tel_Aviv
IM Europe/Isle_of_Man
IN Asia/Kolkata
IO Indian/Chagos
IQ Asia/Baghdad
IR Asia/Tehran
IS Atlantic/Reykjavik
IT Europe/Rome
JE Europe/Jersey
JM America/Jamaica
JO Asia/Amman
JP Asia/Tokyo
KE Africa/Nairobi
KG Asia/Bishkek
KH Asia/Phnom_Penh
KI Pacific/Tarawa Pacific/Kanton Pacific/Kiritimati
KM Indian/Comoro
KN America/St_Kitts
KP Asia/Pyongyang
KR Asia/Seoul
KW Asia/Kuwait
KY America/Cayman
KZ Asia/Almaty Asia/Qyzylorda Asia/Qostanay Asia/Aqtobe Asia/Aqtau Asia/Atyrau Asia/Oral
LA Asia/Vientiane
LB Asia/Beirut
LC America/St_Lucia
LI Europe/Vaduz
LK Asia/Colombo
LR Africa/Monrovia
LS Africa/Maseru
LT Europe/Vilnius
LU Europe/Luxembourg
LV Europe/Riga
LY Africa/Tripoli
MA Africa/Casablanca
MC Europe/Monaco
MD Europe/Chisinau Europe/Tiraspol
ME Europe/Podgorica
MF America/Marigot
MG Indian/Antananarivo
MH Pacific/Majuro Pacific/Kwajalein
MK Europe/Skopje
ML Africa/Bamako Africa/Timbuktu
MM Asia/Yangon
MN Asia/Ulaanbaatar Asia/Hovd
MO Asia/Macau
MP Pacific/Saipan
MQ America/Martinique
MR Africa/Nouakchott
MS America/Montserrat
MT Europe/Malta
MU Indian/Mauritius
MV Indian/Maldives
MW Africa/Blantyre
MX America/Mexico_City America/Cancun America/Merida America/Monterrey America/Matamoros \
   America/Chihuahua America/Ciudad_Juarez America/Ojinaga America/Mazatlan America/Bahia_Banderas \
   America/Hermosillo America/Tijuana America/Ensenada America/Santa_Isabel
MY Asia/Kuala_Lumpur Asia/Kuching
MZ Africa/Maputo
NA Africa/Windhoek
NC Pacific/Noumea
NE Africa/Niamey
NF Pacific/Norfolk
NG Africa/Lagos
NI America/Managua
NL Europe/Amsterdam
NO Europe/Oslo
NP Asia/Kathmandu
NR Pacific/Nauru
NU Pacific/Niue
NZ Pacific/Auckland Pacific/Chatham
OM Asia/Muscat
PA America/Panama
PE America/Lima
PF Pacific/Tahiti Pacific/Marquesas Pacific/Gambier
PG Pacific/Port_Moresby Pacific/Bougainville
PH Asia/Manila
PK Asia/Karachi
PL Europe/Warsaw
PM America/Miquelon
PN Pacific/Pitcairn
PR America/Puerto_Rico
PS Asia/Gaza Asia/Hebron
PT Europe/Lisbon Atlantic/Madeira Atlantic/Azores
PW Pacific/Palau
PY America/Asuncion
QA Asia/Qatar
RE Indian/Reunion
RO Europe/Bucharest
RS Europe/Belgrade
RU Europe/Moscow Europe/Kaliningrad Europe/Kirov Europe/Volgograd Europe/Astrakhan Europe/Saratov \
   Europe/Ulyanovsk Europe/Samara Asia/Yekaterinburg Asia/Omsk Asia/Novosibirsk Asia/Barnaul \
   Asia/Tomsk Asia/Novokuznetsk Asia/Krasnoyarsk Asia/Irkutsk Asia/Chita Asia/Yakutsk \
   Asia/Khandyga Asia/Vladivostok Asia/Ust-Nera Asia/Magadan Asia/Sakhalin Asia/Srednekolymsk \
   Asia/Kamchatka Asia/Anadyr
RW Africa/Kigali
SA Asia/Riyadh
SB Pacific/Guadalcanal
SC Indian/Mahe
SD Africa/Khartoum
SE Europe/Stockholm
SG Asia/Singapore
SH Atlantic/St_Helena
SI Europe/Ljubljana
SJ Arctic/Longyearbyen Atlantic/Jan_Mayen
SK Europe/Bratislava
SL Africa/Freetown
SM Europe/San_Marino
SN Africa/Dakar
SO Africa/Mogadishu
SR America/Paramaribo
SS Africa/Juba
ST Africa/Sao_Tome
SV America/El_Salvador
SX America/Lower_Princes
SY Asia/Damascus
SZ Africa/Mbabane
TC America/Grand_Turk
TD Africa/Ndjamena
TF Indian/Kerguelen
TG Africa/Lome
TH Asia/Bangkok
TJ Asia/Dushanbe
TK Pacific/Fakaofo
TL Asia/Dili
TM Asia/Ashgabat
TN Africa/Tunis
TO Pacific/Tongatapu
TR Europe/Istanbul Asia/Istanbul
TT America/Port_of_Spain
TV Pacific/Funafuti
TW Asia/Taipei
TZ Africa/Dar_es_Salaam
UA Europe/Kyiv Europe/Simferopol
UG Africa/Kampala
UM Pacific/Wake Pacific/Midway Pacific/Johnston
US America/New_York America/Detroit America/Kentucky/Louisville America/Kentucky/Monticello \
   America/Indiana/Indianapolis America/Indiana/Vincennes America/Indiana/Winamac \
   America/Indiana/Marengo America/Indiana/Petersburg America/Indiana/Vevay America/Chicago \
   America/Indiana/Tell_City America/Indiana/Knox America/Menominee America/North_Dakota/Center \
   America/North_Dakota/New_Salem America/North_Dakota/Beulah America/Denver America/Boise \
   America/Phoenix America/Los_Angeles America/Anchorage America/Juneau America/Sitka \
   America/Metlakatla America/Yakutat America/Nome America/Adak Pacific/Honolulu America/Atka \
   America/Shiprock
UY America/Montevideo
UZ Asia/Tashkent Asia/Samarkand
VA Europe/Vatican
VC America/St_Vincent
VE America/Caracas
VG America/Tortola
VI America/St_Thomas America/Virgin
VN Asia/Ho_Chi_Minh
VU Pacific/Efate
WF Pacific/Wallis
WS Pacific/Apia
XK Europe/Belgrade
YE Asia/Aden
YT Indian/Mayotte
ZA Africa/Johannesburg
ZM Africa/Lusaka
ZW Africa/Harare
";

/// Countries whose people really are spread over their time zones, so that the usual one is
/// only a guess. In the others with several, nearly everyone has the usual one.
const SPREAD: &[&str] = &[
    "AQ", "AU", "BR", "CA", "CD", "FM", "ID", "KI", "MN", "MX", "RU", "UM", "US",
];

/// The languages accounts get; where a proxy exits elsewhere, they keep their own.
pub(super) const LOCALES: &[(&str, &str)] = &[
    ("AU", "en_AU.UTF-8"),
    ("CA", "en_CA.UTF-8"),
    ("CN", "zh_CN.UTF-8"),
    ("DE", "de_DE.UTF-8"),
    ("FR", "fr_FR.UTF-8"),
    ("GB", "en_GB.UTF-8"),
    ("HK", "zh_HK.UTF-8"),
    ("IN", "en_IN.UTF-8"),
    ("JP", "ja_JP.UTF-8"),
    ("KR", "ko_KR.UTF-8"),
    ("NL", "nl_NL.UTF-8"),
    ("SG", "en_SG.UTF-8"),
    ("TH", "th_TH.UTF-8"),
    ("TW", "zh_TW.UTF-8"),
    ("US", "en_US.UTF-8"),
    ("VN", "vi_VN.UTF-8"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Country {
    pub(super) code: &'static str,
    zones: &'static str,
}

impl Country {
    /// By its two-letter code. `None` for what services say of an address that is in no
    /// country, such as `XX`, `T1` or `EU`.
    pub(super) fn find(code: &str) -> Option<Self> {
        Self::all().find(|country| country.code.eq_ignore_ascii_case(code))
    }

    pub(super) fn all() -> impl Iterator<Item = Self> {
        ZONES.lines().filter_map(|line| {
            let (code, zones) = line.split_once(' ')?;
            Some(Self { code, zones })
        })
    }

    pub(super) fn zones(self) -> impl Iterator<Item = &'static str> {
        self.zones.split_ascii_whitespace()
    }

    /// The time zone most people there have.
    pub(super) fn usual_zone(self) -> Option<&'static str> {
        self.zones().next()
    }

    /// Whether [`Self::usual_zone`] is only a guess.
    pub(super) fn is_spread(self) -> bool {
        SPREAD.contains(&self.code)
    }

    /// Whether `zone`, by the name Linux has, is a time zone of this country.
    pub(super) fn has(self, zone: &str) -> bool {
        self.zones().any(|name| name == zone)
    }

    pub(super) fn locale(self) -> Option<&'static str> {
        LOCALES
            .iter()
            .find_map(|(code, locale)| (*code == self.code).then_some(*locale))
    }
}
