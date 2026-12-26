//! Keys, secrets and certificates: passphrase (CS/EN wordlists), PIN, random
//! bytes, backup codes, password strength, Ed25519/RSA key pairs (PEM + OpenSSH),
//! and X.509 certificate decoding (PEM/DER).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    BytesFormat, KeyAlgo, Out, PassCase, PassLang, PassSep, Plan, check_cancel, format_decimal, tr,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ed25519_dalek::{
    SigningKey,
    pkcs8::{EncodePrivateKey, EncodePublicKey, spki::der::pem::LineEnding},
};
use rand::RngCore;
use rsa::RsaPrivateKey;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use ssh_key::{LineEnding as SshLineEnding, PrivateKey as SshPrivateKey};
use std::{
    collections::HashSet,
    fs,
    sync::atomic::AtomicBool,
};
use x509_parser::{
    extensions::{GeneralName, ParsedExtension},
    pem::parse_x509_pem,
    prelude::*,
};

/// Rejection-sampled uniform random integer in `0..max` from `OsRng`.
fn rand_below(max: usize) -> usize {
    if max <= 1 {
        return 0;
    }
    let m = max as u64;
    let limit = (u64::MAX / m) * m;
    let mut buf = [0u8; 8];
    loop {
        rand::rngs::OsRng.fill_bytes(&mut buf);
        let v = u64::from_le_bytes(buf);
        if v < limit {
            return (v % m) as usize;
        }
    }
}

// 512 common lowercase English words (9 bits of entropy per word).
pub const WORDS_EN: &str = "\
abroad absorb academy accent acid acorn acre action active actor adapt admire adobe adult advice aerial \
afford agency agenda agent agile aim airline airport aisle alarm album alcove algae alias alley alloy \
almond alpaca alpha alpine amber ambient amble amount ample amulet anchor angel angle ankle annex annual \
answer antique antler anvil apex apology apple apricot apron arbor arcade arch archer archive arctic arena \
argue armor aroma arrival arrow artist ascent ash aspect aspen asset astral atlas atom attic auburn \
auction audio august aunt autumn avatar avenue award awning axle backpack bacon badge badger bagel bakery \
balance balcony ballad ballet balloon bamboo banana bandit banjo banner banquet barley barn barrel basalt \
basil basin basket batch baton bay bazaar beach beacon beagle beam bean bear beard beaver bed \
beech beetle begin bell belt bench beret berry beryl bias bicycle billow binder bingo birch bird \
biscuit bison blanket blaze blend blender blimp blink blizzard blossom blouse blue blush boat bobcat body \
boiler bolt bonfire bonnet bonsai book border bottle boulder bounce bouquet bowl box brace braid brain \
branch brass brave bread breeze brick bridge brief bright brim brine brisk broad bronze brook broom \
brother brown brush bubble bucket buckle budget buffalo bugle builder bulb bundle bunny burlap burrow bus \
bush butter button buzz cabin cable cactus cadence cadet cafe cake calm camel camera camp canal \
canary candle candy canoe canopy canvas canyon cape capital capsule captain carafe caramel carbon cargo carpet \
carrot cart carton cascade cashew castle catalog cavern cedar celery cellar cello cement census ceramic chalk \
chamber channel chapel chapter charm chart chase cheek cheese cheetah cherry chess chest chestnut chicken chime \
chimney chin chisel choir chorus cider cinema circle circus city civic clam clarity clay clever cliff \
climate climb clinic cloak clock closet cloud clover clown cluster coach coast cobalt cobweb cocoa coconut \
coffee coin collar colony column comedy comet comfort comic compass concert condor conifer contour copper coral \
cork corn corner cosmos cottage cotton couch cougar country courage cousin cove cowboy crab cradle craft \
crane crater crayon cream credit creek crew cricket crisp crocus crown cruise crystal cube cuckoo cup \
curfew curious current curtain curve cushion custom cycle cymbal cypress dahlia dairy daisy dance dancer dawn \
decade decimal decoy deer degree delight delta denim depot derby desert design desk dessert detail detour \
dew diagram dial diamond diary diesel dinner direct disco dish divide doctor dolphin domain domino donkey \
door dove dragon drama drawer dream dress drift drill drink drizzle drum duck dune dusk dust \
eagle early earth easel east echo eclipse edge editor eel effort egg elbow elder elegant elephant \
elixir elk elm embassy ember emerald empire empty enamel encore engine envoy epoch equal equator era \
errand escape espresso essay estate ethics evening exact exam exhibit exit expert expo fabric facet factor \
falcon fame family fancy farmer fashion faucet feast feather fedora fence fennel fern ferry festival fiber \
fiddle field fig figure filament filter final finch finger fir fire fish fjord flag flame flask \
flavor fleet flint flock flora flour flower flute focus fog folder folk forest forge fork formula \
fort fossil fountain fox frame free fresh fridge friend frog frontier frost fruit fudge funnel furnace \
future gadget galaxy gallery gallon garage garden garlic garnet gate gather gauge gazelle gecko gelato gem \
gentle geology gerbil geyser ginger giraffe glacier glad glass glider glow goat goblet gold golf gondola \
goose gorge gospel gown grain granite grape graph grass gravel gravy great green grid grill grove \
guard guava guest guide guitar gull gumdrop gym habit hammer hammock hamster hand handle harbor harmony \
harp harvest hat hatchet hawk hazel heart hearth hedge helium helmet hemp hen herb hermit heron \
highway hiker hill hinge hippo history hobby hockey holiday hollow honey hood hook horizon horn horse \
hotel hound house humble humor hunter hut icon idea igloo iguana image inch index ink \
inlet inn insect iris island ivory ivy jacket jaguar jam jar jasmine jeans jelly jersey \
jet jetty jewel jigsaw journal journey judge juice jumbo jungle junior jury kale kayak kelp \
kettle key keyboard kidney kimono kind king kiosk kitchen kite kitten kiwi knee knight knot \
koala label lace ladder ladle lagoon lake lamb lamp lantern laptop larch lark laser latch \
laurel lava lawn lawyer layer leaf ledge lemon lens lentil leopard letter lettuce level lever \
library lilac lily lime linen lion liquid list lizard llama lobby lobster locker lodge loft \
logic lotus lounge lucky lullaby lumber lunar lunch lute lynx lyric magnet magpie mail mango \
manor maple march margin marina market marmot marsh mascot mask matrix mayor meadow medal melody \
melon member memory mentor menu merit meteor method metro middle mile milk mill mineral mint \
minute mirror mist mitten mixer moat model modest moment monk moon moose morning moss moth \
motor mound mountain mouse muffin mule mural museum mushroom music mustang mustard myth napkin narrow \
nation native nature navy nebula nectar needle neon nest net newt nickel night noble noodle \
north notch notice novel nugget number nurse nutmeg nylon oak oar oasis oat ocean octave \
octopus olive omelet onion opal opera optic orange orbit orchid organ origin osprey otter oval \
oven owl oxygen oyster paddle page pagoda paint palace palette palm pan pancake panda panel \
panther pantry papaya paper parka parrot parsley party pasta pastry patch path patio pause peach \
peacock peak peanut pear pebble pecan pedal pelican pencil";

// 1024 common lowercase ASCII-only Czech words (easy to type, no diacritics).
pub const WORDS_CS: &str = "\
abakus achyl agenda akord akrobat aktiva album alej alibi almanach ampule andel anekdota antena antika antilopa \
aparat apel apetit archa archiv aroma artikl asfalt aspekt atlas atom atrium aura autor avokado azur \
bajka bakelit balans balkon balon balzam banan banda banket banka barak baron barva bazen bedna beton \
bicykl bidlo bionika blesk bobek bohaty borovice brada brana bratr briketa brod bruska buben buchta budik \
bufet buket bytost celer cena cesta cetka cibule cihla cirkus citron cizina clona clun cvikla dalka \
danek darce datum davka debata decibel defekt dehet dekret delta denik deska detekce diamant diktat dilna \
dioda diplomat disko divak dlaha dluh doba dohoda dojem doklad doktor dolina domov dopis dorost dosah \
dotaz drak drama drat drobek drozd druh duben duha duch dulek dum dvere dym efekt echo \
ekipa elita emoce etapa etika exkurze expert fabula fakt fakulta farma fasada fazole fenix fikus film \
filtr finta firma flauta flora flotila fokus fond forma fotka foton fraze fronta funkce galaxie galerie \
galop garaz garda gejzir gen gesto glosa graf granit gril guma hadice haka hala halva hamr \
harfa hasic havran hejno helma herba herold hertz heslo hlad hlas hlina hloubka hmota hnizdo hoboj \
hokej holub honba hora horko houba housle hrabe hrad hrana hreben hrib hrom hrot hruska hudba \
humr husa hvozd hybrid hydra ikona index info inkaso ironie jablko jadro jakost jantar jasen javor \
jedle jelen jetel jikra jiskra jitro jizba jizva jubileum kabel kabina kadet kajak kakao kaktus kalibr \
kalich kaluz kamen kamera kamna kanal kanon kanvas kapka kaple kapr karat karta karton kasna kasta \
katoda kava kazeta kedluben kelim keson kilo kiosk kladivo klakson klarinet klas klavir klec klenba klerik \
klic klika klima klin klobouk klon kluk kniha kobra kohout kokon kokos kolac kolar kolem kolej \
koleno kolik kolmo kolos komar komedie komin komoda kompas konev konik konope kopec kopie kopr koral \
kord korek koren koridor kornet koruna kosik kosmos kotel kotva koule kout kovar koza krab krach \
kraj kram krasa krava krem kresba krev krik krimi krok kroupa krov krtek kruh krupa krystal \
kryt kufr kukla kulich kulisa kult kupon kurier kurt kus kutil kuze kvadr kvartet kvas kvet \
kviz kytka labut lahev lampa lano laska latka lavice lavka lazen lektor lemur lesk lesni letak \
letec letmo letos levice levny liana liga liker lila lilie limit limonada linka lipa lira lirik \
liska list litr lodivod loft logik lokal lom lopata lord losos lotos louka lovec loze lucerna \
luh luka lupa lupen lux lvice lyra macis magie magnet majak major makak maketa makro malba \
maler malina malta mamut mana mandl mango manik manta mapa margarin marin maska maslo maso mast \
matka meandr mec medik meduza melasa melon melta menza merunka mesto meta metal metan metr metro \
meze mikina mila milion mimo mina mince mini minor minus minuta mir misa mise miska misto \
mix mlha mlyn mlok mnich mnoho moc modal model modra mohyla moka mokry mol mole monitor \
mono mora moral more mosaz most motak motek motiv motor motyl mouka moudry mrak mramor mraz \
mreza mrkev mroz mudrc muzeum mydlo mysl myto nabor nacrt nadace nadeje nadoba nafta nahoda najem \
nakup nalet namet napad narod nastroj navod navrh nebe nedele nehet nektar nerost nerv netopyr nevesta \
nitka nocleh noha norma nota notebook novela nozdra nuda obal obava obcan obed obec obklad oblek \
obor obraz obruc obsada obsah obuv ocas ocel ocet ocean odbor odboj odkaz odlesk odliv odmena \
odpor odraz odtok odvar odvoz ohen ohrada okap okno okraj okruh okurka olej oliva olovo omacka \
omyl opasek opera opice opora oprava optika orbit orel organ orion orka ornament osada osoba ospaly \
ostin ostrov otazka otok otvor ovace oval oves ovoce ozon padak paket palac palba palec paleta \
palma paluba pamet panak panel panter paprika para park parka parnik paroh parta paruka pasek pasta \
pata patka patra pavouk pecen pecet pekar peklo pelikan pena penize pepel pepr perla peron pesto \
petka piano pilka pilot pirat pisek pismo pist pizza plan planeta plast plat platno plech ples \
plod plot pluh plyn pohyb pohod pokoj pokrok pokus pole police pomoc ponor popel porce port \
posel post potok poukaz pout povrch pozor prah prach prales pramen pravo prsten pruh prut prvek \
pstruh ptak pudink pudr pujcka pult pumpa puntik pupen pusa pyramid pytel pytlik rada radar radek \
radio radost raketa rameno rampa rande rana rarita rasa razit refren regal region rekord remeslo renta \
reset revir rezba ring risk riziko robot rocenka rogalo roh rokle role roleta roman rondo ropa \
rosa rostlina rotace rotor roura rovina roza rozum ruda ruka rukav rula runda ruta rutina ruze \
ryba rybar rychly rytir sacek sada safir sako sala salama salat salon samet sanita sankce saten \
sauna sazba sazka sbor scena sedak sedlo sekce sekera sekunda semeno senat senor serie sestra setba \
sezona sfera signal sikmo sila silak silon sipka sirup sito skanzen skaut skica sklad sklep sklo \
skok skola skot skrin skrob skvrna slaby sladek sladky slama slava sled sliva sloha slon slovo \
slunce slupka smalt smena smer smich smola smrk snad snaha snek sobol socha sokl sokol solo \
sonda sopka sotva soused sova splec spona sport sprava sprcha sraz srdce srna srub stado stan \
statek stav steh step stin stopa strach strana strec strep strik strom strop stul styl sud \
sudba suma supka svah sval svat svaz sved svet svit svod syr sytost tabak tabule tahoun \
takt talir tank tarok tavba taxa tema tempo tenis teorie tepna teren termin terno test teze \
ticho tip tisk tkac tlak tma tmel tonik topaz topol touha trava tramp trasa trdlo trest \
trh trik trio trn tron trop truhla trumf trysk tubus tucet tuha tuk tuna tunel turnaj \
tvar tvrz tyden tygr typ ubor ucel ucet udaj udiv uklad ulom umel unie unik unor \
urad uran urok usek usmev uspech ustav usvit utek utok uval uzel uzit vaha vak vana \
vata vaza vcera veda vedec vedro veka velky vena vera vers vest veta vevoda vez vichr \
viko vila vina vino vira vitr viza vklad vlas vlak vlk vnuk voda vodik vojak volt \
vona vosa vosk voz vrana vrch vrt vsak vtip vun vzor web zaba zar zdar zed \
zele zem zima zinek zisk zivot zlat zleb zmaz znak znal znat zob zodiak zrak zred";

pub fn word_list(lang: PassLang) -> Vec<&'static str> {
    let raw = match lang {
        PassLang::English => WORDS_EN,
        PassLang::Czech => WORDS_CS,
    };
    let mut seen = HashSet::new();
    raw.split_whitespace()
        .filter(|w| w.chars().count() >= 3 && seen.insert(*w))
        .collect()
}

pub fn passphrase_action(plan: &Plan, en: bool) -> Result<Out, String> {
    let list = word_list(plan.pass_lang);
    let words_n = plan.pass_words.clamp(3, 16);
    let count = plan.count.clamp(1, 50);
    let sep = match plan.pass_sep {
        PassSep::Hyphen => "-",
        PassSep::Space => " ",
        PassSep::Dot => ".",
        PassSep::Underscore => "_",
        PassSep::None => "",
    };
    let mut results = Vec::with_capacity(count);
    for _ in 0..count {
        let mut chosen: Vec<String> = (0..words_n)
            .map(|_| {
                let w = list[rand_below(list.len())];
                match plan.pass_case {
                    PassCase::Lower => w.to_owned(),
                    PassCase::Upper => w.to_uppercase(),
                    PassCase::Title => {
                        let mut chars = w.chars();
                        chars
                            .next()
                            .map(|c| c.to_uppercase().chain(chars).collect())
                            .unwrap_or_default()
                    }
                }
            })
            .collect();
        if plan.pass_digit {
            let at = rand_below(words_n);
            chosen[at].push_str(&rand_below(10).to_string());
        }
        results.push(chosen.join(sep));
    }
    let bits = (words_n as f64) * (list.len() as f64).log2()
        + if plan.pass_digit { (words_n as f64 * 10.0).log2() } else { 0.0 };
    Ok(Out {
        text: results.join("\n"),
        note: format!(
            "~{} {} ({} {})",
            format_decimal(bits, 0, en),
            tr(en, "bitů entropie", "bits entropy"),
            list.len(),
            tr(en, "slov ve slovníku", "words in list")
        ),
        extension: "txt",
        ..Default::default()
    })
}

fn is_bad_pin(pin: &str, avoid_repeats: bool, avoid_sequences: bool) -> bool {
    let bytes = pin.as_bytes();
    if avoid_repeats {
        if bytes.iter().all(|&b| b == bytes[0]) {
            return true;
        }
        if bytes.windows(3).any(|w| w[0] == w[1] && w[1] == w[2]) {
            return true;
        }
    }
    if avoid_sequences && bytes.len() >= 3 {
        let asc = bytes.windows(2).all(|w| w[1] == w[0].saturating_add(1));
        let desc = bytes.windows(2).all(|w| w[0] == w[1].saturating_add(1));
        if asc || desc {
            return true;
        }
    }
    false
}

pub fn pin_action(plan: &Plan, en: bool) -> Result<Out, String> {
    let len = plan.length.clamp(3, 16);
    let count = plan.count.clamp(1, 100);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let mut pin = String::new();
        for _ in 0..50 {
            pin.clear();
            for _ in 0..len {
                pin.push((b'0' + rand_below(10) as u8) as char);
            }
            if !is_bad_pin(&pin, plan.avoid_repeats, plan.avoid_sequences) {
                break;
            }
        }
        out.push(pin);
    }
    let bits = (len as f64) * 10.0_f64.log2();
    Ok(Out {
        text: out.join("\n"),
        note: format!("~{} {}", format_decimal(bits, 0, en), tr(en, "bitů", "bits")),
        extension: "txt",
        ..Default::default()
    })
}

pub fn random_bytes_action(plan: &Plan, en: bool) -> Result<Out, String> {
    let len = plan.length.clamp(1, 4096);
    let mut bytes = vec![0u8; len];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let text = match plan.bytes_format {
        BytesFormat::Hex => super::hashes::hex_lower(&bytes),
        BytesFormat::HexUpper => super::hashes::hex_lower(&bytes).to_ascii_uppercase(),
        BytesFormat::Base64 => STANDARD.encode(&bytes),
        BytesFormat::Base64Url => URL_SAFE_NO_PAD.encode(&bytes),
        BytesFormat::RustArray => {
            let items: Vec<String> = bytes.iter().map(|b| format!("0x{b:02x}")).collect();
            format!("[{}]", items.join(", "))
        }
    };
    Ok(Out {
        text,
        note: format!("{len} B ({} {})", len * 8, tr(en, "bitů", "bits")),
        extension: "txt",
        ..Default::default()
    })
}

pub fn backup_codes_action(plan: &Plan, en: bool) -> Result<Out, String> {
    let count = plan.count.clamp(1, 100);
    let len = plan.length.clamp(4, 32);
    let group = plan.backup_group.clamp(0, 8);
    let alphabet: &[u8] = if plan.backup_unambiguous {
        b"23456789ABCDEFGHJKMNPQRSTUVWXYZ"
    } else {
        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    };
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(count);
    let mut attempts = 0;
    while out.len() < count && attempts < count * 20 {
        attempts += 1;
        let raw: String = (0..len)
            .map(|_| alphabet[rand_below(alphabet.len())] as char)
            .collect();
        let formatted = if group > 0 {
            raw.as_bytes()
                .chunks(group)
                .map(|c| std::str::from_utf8(c).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("-")
        } else {
            raw
        };
        if seen.insert(formatted.clone()) {
            out.push(formatted);
        }
    }
    let bits = (len as f64) * (alphabet.len() as f64).log2();
    Ok(Out {
        text: out.join("\n"),
        note: format!("{} × ~{} {}", out.len(), format_decimal(bits, 0, en), tr(en, "bitů", "bits")),
        extension: "txt",
        ..Default::default()
    })
}

const COMMON_PASSWORDS: &[&str] = &[
    "password", "password1", "password123", "123456", "12345678", "123456789", "1234567890",
    "qwerty", "qwertyuiop", "qwertz", "abc123", "admin", "letmein", "welcome", "monkey",
    "dragon", "master", "shadow", "sunshine", "princess", "football", "iloveyou", "heslo",
    "heslo123", "tajneheslo", "praha", "brno", "slunce", "zima", "kocka", "trustno1", "starwars",
    "passw0rd", "adobe123", "000000", "111111", "654321", "qwerty123", "asdfgh", "zxcvbn",
];

const KEYBOARD_ROWS: &[&str] = &[
    "1234567890",
    "qwertyuiop",
    "qwertzuiop",
    "asdfghjkl",
    "zxcvbnm",
    "yxcvbnm",
];

#[derive(Clone, Debug)]
pub struct StrengthReport {
    pub score: u8, // 0..=4
    pub entropy_bits: f64,
    pub crack_offline: String,
    pub crack_online: String,
    pub findings: Vec<String>,
}

fn human_duration(seconds: f64, en: bool) -> String {
    if !seconds.is_finite() || seconds > 1e18 {
        return tr(en, "miliardy let", "billions of years");
    }
    if seconds < 1.0 {
        return tr(en, "okamžitě", "instantly");
    }
    let units: &[(f64, &str, &str)] = &[
        (31_557_600.0, "let", "years"),
        (86_400.0, "dní", "days"),
        (3_600.0, "hodin", "hours"),
        (60.0, "minut", "minutes"),
        (1.0, "sekund", "seconds"),
    ];
    for &(size, cs, eng) in units {
        if seconds >= size {
            let v = (seconds / size).round();
            return format!("{v:.0} {}", if en { eng } else { cs });
        }
    }
    tr(en, "okamžitě", "instantly")
}

pub fn analyze_password(pw: &str, user_words: &str, en: bool) -> StrengthReport {
    if pw.is_empty() {
        return StrengthReport {
            score: 0,
            entropy_bits: 0.0,
            crack_offline: human_duration(0.0, en),
            crack_online: human_duration(0.0, en),
            findings: vec![tr(en, "Zadej heslo k otestování.", "Enter a password to check.")],
        };
    }
    let analyzed: String = pw.chars().take(256).collect();
    let len = analyzed.chars().count();
    let lower = analyzed.to_lowercase();
    let reversed: String = lower.chars().rev().collect();

    let has_lower = analyzed.chars().any(|c| c.is_lowercase());
    let has_upper = analyzed.chars().any(|c| c.is_uppercase());
    let has_digit = analyzed.chars().any(|c| c.is_ascii_digit());
    let has_symbol = analyzed.chars().any(|c| !c.is_alphanumeric() && !c.is_whitespace());
    let has_space = analyzed.chars().any(char::is_whitespace);
    let has_unicode = analyzed.chars().any(|c| !c.is_ascii());

    let mut pool = 0u32;
    if has_lower { pool += 26; }
    if has_upper { pool += 26; }
    if has_digit { pool += 10; }
    if has_symbol { pool += 32; }
    if has_space { pool += 1; }
    if has_unicode { pool += 64; }
    let pool = pool.max(1);

    let mut bits = (len as f64) * (pool as f64).log2();
    let mut findings = Vec::new();
    let mut penalty = 0.0;

    if COMMON_PASSWORDS.contains(&lower.as_str()) {
        findings.push(tr(en, "Velmi běžné heslo — útočník ho vyzkouší jako první.", "Very common password — attackers try this first."));
        penalty += 60.0;
        bits = bits.min(12.0);
    } else if COMMON_PASSWORDS.contains(&reversed.as_str()) {
        findings.push(tr(en, "Běžné heslo napsané pozpátku.", "Common password written backwards."));
        penalty += 50.0;
        bits = bits.min(16.0);
    }
    // Check user-supplied personal words.
    for word in user_words
        .split([',', ';', ' ', '\n', '\t'])
        .map(|w| w.trim().to_lowercase())
        .filter(|w| w.chars().count() >= 3)
    {
        if lower.contains(&word) {
            findings.push(format!("{}: „{word}“", tr(en, "Obsahuje zadané osobní slovo", "Contains a supplied personal word")));
            penalty += 22.0;
        }
    }
    // Repetition check (e.g. `abcabcabc` or `aaaa`).
    let unique_chars: HashSet<char> = analyzed.chars().collect();
    if len >= 4 && unique_chars.len() <= 2 {
        findings.push(tr(en, "Heslo obsahuje jen 1–2 různé znaky.", "Password uses only 1–2 distinct characters."));
        penalty += 30.0;
    } else if len >= 6 {
        for pat_len in 2..=(len / 2).min(8) {
            let pat: String = lower.chars().take(pat_len).collect();
            let repeated = pat.repeat(len.div_ceil(pat_len));
            if repeated.starts_with(&lower) {
                findings.push(tr(en, "Opakující se vzor znaků.", "Repeating character pattern."));
                penalty += 25.0;
                break;
            }
        }
    }
    // Keyboard walk detection.
    for row in KEYBOARD_ROWS {
        let rev: String = row.chars().rev().collect();
        for w in 0..row.len().saturating_sub(3) {
            let sub = &row[w..w + 4];
            let sub_r = &rev[w..w + 4];
            if lower.contains(sub) || lower.contains(sub_r) {
                findings.push(tr(en, "Posloupnost znaků na klávesnici.", "Keyboard sequence detected."));
                penalty += 18.0;
                break;
            }
        }
    }
    // Date-like patterns (`19/07/1985`, `1990-05-17`, `1985`).
    if analyzed.chars().filter(char::is_ascii_digit).count() >= 4
        && (lower.contains('/') || lower.contains('.') || lower.contains('-') || len == 8)
    {
        let digits: String = analyzed.chars().filter(char::is_ascii_digit).collect();
        if digits.contains("19") || digits.contains("20") {
            findings.push(tr(en, "Vypadá, že obsahuje rok nebo datum.", "Appears to contain a year or date."));
            penalty += 14.0;
        }
    }
    // Multi-word passphrase bonus: spaces with 4+ distinct words are hard to guess.
    let word_count = analyzed.split_whitespace().count();
    if word_count >= 4 {
        bits = bits.max((word_count as f64) * 11.0);
    }

    let eff_bits = (bits - penalty).max(0.0);
    let guesses = 2.0_f64.powf(eff_bits.min(120.0));
    let crack_offline = human_duration(guesses / 10_000_000_000.0, en); // 10^10/s fast hash
    let crack_online = human_duration(guesses / 100.0, en); // 100/s online throttled

    let score = if eff_bits < 25.0 {
        0
    } else if eff_bits < 40.0 {
        1
    } else if eff_bits < 55.0 {
        2
    } else if eff_bits < 75.0 {
        3
    } else {
        4
    };
    if len < 10 {
        findings.push(tr(en, "Zvaž delší heslo (aspoň 12–16 znaků nebo 4+ náhodných slov).", "Consider a longer password (at least 12–16 chars or 4+ random words)."));
    }
    StrengthReport {
        score,
        entropy_bits: eff_bits,
        crack_offline,
        crack_online,
        findings,
    }
}

pub fn strength_action(plan: &Plan, en: bool) -> Result<Out, String> {
    let report = analyze_password(&plan.text, &plan.user_words, en);
    let label = match (report.score, en) {
        (0, true) => "Very weak (0/4)",
        (0, false) => "Velmi slabé (0/4)",
        (1, true) => "Weak (1/4)",
        (1, false) => "Slabé (1/4)",
        (2, true) => "Fair (2/4)",
        (2, false) => "Střední (2/4)",
        (3, true) => "Strong (3/4)",
        (3, false) => "Silné (3/4)",
        (_, true) => "Very strong (4/4)",
        (_, false) => "Velmi silné (4/4)",
    };
    let mut lines = vec![
        format!("{}: {label}", tr(en, "Hodnocení", "Rating")),
        format!("{}: ~{} {}", tr(en, "Odhad entropie", "Estimated entropy"), format_decimal(report.entropy_bits, 1, en), tr(en, "bitů", "bits")),
        format!("{}: {}", tr(en, "Prolomení offline (rychlý hash)", "Offline crack (fast hash)"), report.crack_offline),
        format!("{}: {}", tr(en, "Prolomení online (100 pokusů/s)", "Online crack (100 tries/s)"), report.crack_online),
    ];
    if !report.findings.is_empty() {
        lines.push(String::new());
        lines.push(tr(en, "Poznatky:", "Findings:"));
        for f in &report.findings {
            lines.push(format!("• {f}"));
        }
    }
    Ok(Out {
        text: lines.join("\n"),
        note: label.into(),
        extension: "txt",
        ..Default::default()
    })
}

pub fn key_pair_action(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    let comment = plan.key_comment.trim();
    match plan.key_algo {
        KeyAlgo::Ed25519 => {
            let signing = SigningKey::generate(&mut rand::rngs::OsRng);
            let verifying = signing.verifying_key();
            let pkcs8_pem = signing
                .to_pkcs8_pem(LineEnding::LF)
                .map_err(|e| format!("PKCS#8: {e}"))?
                .to_string();
            let spki_pem = verifying
                .to_public_key_pem(LineEnding::LF)
                .map_err(|e| format!("SPKI: {e}"))?;
            let ed_kp = ssh_key::private::Ed25519Keypair::from_bytes(&signing.to_keypair_bytes())
                .map_err(|e| format!("OpenSSH Ed25519: {e}"))?;
            let mut ssh_key = SshPrivateKey::from(ed_kp);
            if !comment.is_empty() {
                ssh_key.set_comment(comment);
            }
            let ssh_pub_line = ssh_key
                .public_key()
                .to_openssh()
                .map_err(|e| format!("OpenSSH pub: {e}"))?;
            let ssh_priv_pem = ssh_key
                .to_openssh(SshLineEnding::LF)
                .map_err(|e| format!("OpenSSH priv: {e}"))?
                .to_string();
            let fp = ssh_key
                .public_key()
                .fingerprint(ssh_key::HashAlg::Sha256)
                .to_string();
            Ok(Out {
                text: ssh_pub_line,
                note: format!("Ed25519 · {fp}"),
                extension: "pub",
                secondary_text: ssh_priv_pem,
                secondary_label: tr(en, "OpenSSH soukromý klíč", "OpenSSH private key"),
                secondary_ext: "key",
                tertiary_text: spki_pem,
                tertiary_label: tr(en, "Veřejný klíč PEM (SPKI)", "Public key PEM (SPKI)"),
                tertiary_ext: "pem",
                quaternary_text: pkcs8_pem,
                quaternary_label: tr(en, "Soukromý klíč PEM (PKCS#8)", "Private key PEM (PKCS#8)"),
                quaternary_ext: "pem",
                ..Default::default()
            })
        }
        algo @ (KeyAlgo::Rsa2048 | KeyAlgo::Rsa3072 | KeyAlgo::Rsa4096) => {
            let bits = match algo {
                KeyAlgo::Rsa2048 => 2048,
                KeyAlgo::Rsa3072 => 3072,
                _ => 4096,
            };
            check_cancel(cancel, en)?;
            let priv_key = RsaPrivateKey::new(&mut rand::rngs::OsRng, bits)
                .map_err(|e| format!("RSA: {e}"))?;
            let pub_key = priv_key.to_public_key();
            use rsa::pkcs8::{EncodePrivateKey as RsaEncPriv, EncodePublicKey as RsaEncPub};
            let pkcs8_pem = priv_key
                .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
                .map_err(|e| format!("PKCS#8: {e}"))?
                .to_string();
            let spki_pem = pub_key
                .to_public_key_pem(rsa::pkcs8::LineEnding::LF)
                .map_err(|e| format!("SPKI: {e}"))?;
            let ssh_kp = ssh_key::private::RsaKeypair::try_from(&priv_key)
                .map_err(|e| format!("OpenSSH RSA: {e}"))?;
            let mut ssh_key = SshPrivateKey::from(ssh_kp);
            if !comment.is_empty() {
                ssh_key.set_comment(comment);
            }
            let ssh_pub_line = ssh_key
                .public_key()
                .to_openssh()
                .map_err(|e| format!("OpenSSH pub: {e}"))?;
            let ssh_priv_pem = ssh_key
                .to_openssh(SshLineEnding::LF)
                .map_err(|e| format!("OpenSSH priv: {e}"))?
                .to_string();
            let fp = ssh_key
                .public_key()
                .fingerprint(ssh_key::HashAlg::Sha256)
                .to_string();
            Ok(Out {
                text: ssh_pub_line,
                note: format!("RSA-{bits} · {fp}"),
                extension: "pub",
                secondary_text: ssh_priv_pem,
                secondary_label: tr(en, "OpenSSH soukromý klíč", "OpenSSH private key"),
                secondary_ext: "key",
                tertiary_text: spki_pem,
                tertiary_label: tr(en, "Veřejný klíč PEM (SPKI)", "Public key PEM (SPKI)"),
                tertiary_ext: "pem",
                quaternary_text: pkcs8_pem,
                quaternary_label: tr(en, "Soukromý klíč PEM (PKCS#8)", "Private key PEM (PKCS#8)"),
                quaternary_ext: "pem",
                ..Default::default()
            })
        }
    }
}

fn colon_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

fn decode_single_cert(der: &[u8], index: usize, en: bool) -> Result<String, String> {
    let (_, cert) = X509Certificate::from_der(der)
        .map_err(|e| format!("{}: {e}", tr(en, "Neplatný certifikát X.509", "Invalid X.509 certificate")))?;
    let sha1 = Sha1::digest(der);
    let sha256 = Sha256::digest(der);
    let now = chrono::Utc::now().timestamp();
    let nb = cert.validity().not_before.timestamp();
    let na = cert.validity().not_after.timestamp();
    let status = if now < nb {
        format!("{} ({} {})", tr(en, "Ještě neplatný", "Not yet valid"), nb.saturating_sub(now) / 86_400, tr(en, "dní", "days"))
    } else if now > na {
        format!("{} ({} {})", tr(en, "Vypršel", "Expired"), now.saturating_sub(na) / 86_400, tr(en, "dní", "days"))
    } else {
        format!("{} ({} {})", tr(en, "Platný", "Valid"), na.saturating_sub(now) / 86_400, tr(en, "dní zbývá", "days left"))
    };
    let self_signed = if cert.subject() == cert.issuer() {
        match cert.verify_signature(None) {
            Ok(()) => tr(en, "Ano (podpis ověřen)", "Yes (signature valid)"),
            Err(_) => tr(en, "Podle jména ano, ale podpis nesedí", "Same subject/issuer, invalid signature"),
        }
    } else {
        tr(en, "Ne", "No")
    };
    let pub_key_desc = match cert.public_key().parsed() {
        Ok(x509_parser::public_key::PublicKey::RSA(r)) => format!("RSA ({} bits)", r.key_size()),
        Ok(x509_parser::public_key::PublicKey::EC(e)) => format!("EC ({} bytes)", e.data().len()),
        Ok(_) => format!("OID {}", cert.public_key().algorithm.algorithm),
        Err(_) => format!("OID {}", cert.public_key().algorithm.algorithm),
    };
    let mut lines = vec![
        format!("=== {} #{index} ===", tr(en, "Certifikát", "Certificate")),
        format!("{}: v{}", tr(en, "Verze", "Version"), cert.version().0 + 1),
        format!("{}: {}", tr(en, "Sériové číslo", "Serial"), cert.raw_serial_as_string()),
        format!("{}: {}", tr(en, "Předmět (Subject)", "Subject"), cert.subject()),
        format!("{}: {}", tr(en, "Vydavatel (Issuer)", "Issuer"), cert.issuer()),
        format!("{}: {} → {} [{status}]", tr(en, "Platnost", "Validity"), cert.validity().not_before, cert.validity().not_after),
        format!("{}: {pub_key_desc}", tr(en, "Veřejný klíč", "Public key")),
        format!("{}: {}", tr(en, "Podpisový algoritmus", "Signature algorithm"), cert.signature_algorithm.algorithm),
        format!("{}: {self_signed}", tr(en, "Self-signed", "Self-signed")),
        format!("SHA-1:   {}", colon_hex(&sha1)),
        format!("SHA-256: {}", colon_hex(&sha256)),
    ];
    for ext in cert.extensions() {
        match ext.parsed_extension() {
            ParsedExtension::SubjectAlternativeName(san) => {
                let names: Vec<String> = san
                    .general_names
                    .iter()
                    .map(|g| match g {
                        GeneralName::DNSName(d) => format!("DNS:{d}"),
                        GeneralName::IPAddress(ip) => format!("IP:{}", ip.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(".")),
                        GeneralName::RFC822Name(e) => format!("Email:{e}"),
                        GeneralName::URI(u) => format!("URI:{u}"),
                        other => format!("{other:?}"),
                    })
                    .collect();
                lines.push(format!("SAN: {}", names.join(", ")));
            }
            ParsedExtension::BasicConstraints(bc) => {
                lines.push(format!("Basic Constraints: CA={}{}", bc.ca, bc.path_len_constraint.map(|p| format!(", pathLen={p}")).unwrap_or_default()));
            }
            ParsedExtension::KeyUsage(ku) => {
                let mut flags = Vec::new();
                if ku.digital_signature() { flags.push("DigitalSignature"); }
                if ku.non_repudiation() { flags.push("NonRepudiation"); }
                if ku.key_encipherment() { flags.push("KeyEncipherment"); }
                if ku.data_encipherment() { flags.push("DataEncipherment"); }
                if ku.key_agreement() { flags.push("KeyAgreement"); }
                if ku.key_cert_sign() { flags.push("KeyCertSign"); }
                if ku.crl_sign() { flags.push("CRLSign"); }
                lines.push(format!("Key Usage: {}", flags.join(", ")));
            }
            ParsedExtension::ExtendedKeyUsage(eku) => {
                let mut flags = Vec::new();
                if eku.server_auth { flags.push("serverAuth"); }
                if eku.client_auth { flags.push("clientAuth"); }
                if eku.code_signing { flags.push("codeSigning"); }
                if eku.email_protection { flags.push("emailProtection"); }
                if eku.time_stamping { flags.push("timeStamping"); }
                if eku.ocsp_signing { flags.push("ocspSigning"); }
                lines.push(format!("Extended Key Usage: {}", flags.join(", ")));
            }
            ParsedExtension::SubjectKeyIdentifier(ski) => {
                lines.push(format!("SKI: {}", colon_hex(ski.0)));
            }
            ParsedExtension::AuthorityKeyIdentifier(aki) => {
                if let Some(id) = &aki.key_identifier {
                    lines.push(format!("AKI: {}", colon_hex(id.0)));
                }
            }
            _ => {}
        }
    }
    Ok(lines.join("\n"))
}

pub fn decode_certs(bytes: &[u8], en: bool) -> Result<String, String> {
    if bytes.is_empty() {
        return Err(tr(en, "Vlož certifikát (PEM nebo DER) nebo vyber soubor.", "Paste a certificate (PEM or DER) or select a file."));
    }
    // Check if input is PEM (potentially multiple certificates).
    if let Ok(text) = std::str::from_utf8(bytes)
        && text.contains("-----BEGIN ")
    {
        if text.contains("PRIVATE KEY-----") {
            return Err(tr(
                en,
                "Toto je soukromý klíč, ne certifikát. Nevkládej soukromé klíče.",
                "This is a private key, not a certificate. Do not paste private keys here.",
            ));
        }
        if text.contains("CERTIFICATE REQUEST-----") {
            return Err(tr(
                en,
                "Toto je žádost o certifikát (CSR), nikoli samotný certifikát.",
                "This is a certificate signing request (CSR), not a certificate.",
            ));
        }
        let mut rest = bytes;
        let mut reports = Vec::new();
        while !rest.is_empty() && reports.len() < 50 {
            let Ok((rem, pem)) = parse_x509_pem(rest) else {
                break;
            };
            if pem.label == "CERTIFICATE" || pem.label == "TRUSTED CERTIFICATE" {
                reports.push(decode_single_cert(&pem.contents, reports.len() + 1, en)?);
            }
            rest = rem;
        }
        if reports.is_empty() {
            return Err(tr(en, "V PEM vstupu nebyl nalezen žádný certifikát.", "No certificate found in the PEM input."));
        }
        return Ok(reports.join("\n\n"));
    }
    decode_single_cert(bytes, 1, en)
}

pub fn cert_decode_action(plan: &Plan, en: bool) -> Result<Out, String> {
    let bytes = if let Some(path) = plan.files.first() {
        let size = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
        if size > 5_000_000 {
            return Err(tr(en, "Soubor je větší než 5 MB.", "File is larger than 5 MB."));
        }
        fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?
    } else {
        plan.text.as_bytes().to_vec()
    };
    let text = decode_certs(&bytes, en)?;
    let count = text.matches("=== ").count();
    Ok(Out {
        text,
        note: format!("{count} {}", tr(en, "certifikátů", "certificates")),
        extension: "txt",
        ..Default::default()
    })
}
