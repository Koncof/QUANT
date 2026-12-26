//! Templates of texts that people usually start from. Not legal advice.
use crate::form::{day, written};

fn when(s: &str, en: bool) -> Option<String> {
    day(s).map(|d| written(d, en))
}
pub fn nda(v: &[&str], en: bool) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let (first, second, purpose, years) = (at(0), at(1), at(2), at(3).parse::<u32>().ok().filter(|y| (1..=50).contains(y))?);
    if first.is_empty() || second.is_empty() || purpose.is_empty() {
        return None;
    }
    let (date, place) = (when(at(5), en)?, at(6));
    let fine = at(4).replace([' ', '\u{a0}'], "").parse::<u64>().ok();
    let one = |s: &str| s.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ");
    Some(if en {
        let fine = fine.map_or(String::new(), |f| format!("\nFor each proven breach the breaching party pays CZK {f}. This does not limit the right to damages."));
        format!("Non-disclosure agreement\n\n# Parties\n1. {}\n2. {}\n\n# 1. Purpose\nThe parties share confidential information for this purpose: {purpose}.\n\n# 2. Confidential information\nConfidential information is all information that one party gives to the other in any form and that is marked as confidential or is clearly confidential by its nature. It is not information that is public, that the party already had lawfully, or that it obtained lawfully from someone else.\n\n# 3. Duties\nThe receiving party uses the information only for the purpose above, protects it as its own, and gives it only to people who need it and are bound by the same duty. It may disclose the information when the law requires it, and tells the other party in advance if it can.\n\n# 4. Duration\nThe duty lasts {years} years from signing. On request the receiving party returns or destroys the information without delay.{fine}\n\n# 5. Final provisions\nThis agreement is governed by Czech law. Changes must be in writing. Each party receives one copy.\n\n{place} {date}\n\n\n..............................          ..............................\n{}          {}", one(first), one(second), first.lines().next()?, second.lines().next()?)
    } else {
        let fine = fine.map_or(String::new(), |f| format!("\nZa každé prokázané porušení zaplatí porušující strana smluvní pokutu {f} Kč. Právo na náhradu škody tím není dotčeno."));
        format!("Dohoda o mlčenlivosti\n\n# Smluvní strany\n1. {}\n2. {}\n\n# 1. Účel\nStrany si předávají důvěrné informace za tímto účelem: {purpose}.\n\n# 2. Důvěrné informace\nDůvěrné jsou všechny informace, které jedna strana předá druhé v jakékoli podobě a které jsou jako důvěrné označené nebo je jejich důvěrnost zřejmá z povahy. Důvěrné nejsou informace, které jsou veřejné, které strana už oprávněně měla nebo které oprávněně získala od někoho jiného.\n\n# 3. Povinnosti\nPřijímající strana použije informace jen k uvedenému účelu, chrání je jako vlastní a zpřístupní je jen lidem, kteří je potřebují a jsou vázáni stejnou povinností. Informace může poskytnout, když to ukládá zákon. Pokud smí, druhou stranu na to předem upozorní.\n\n# 4. Doba trvání\nPovinnost mlčenlivosti trvá {years} let od podpisu. Na požádání přijímající strana informace bez odkladu vrátí nebo zničí.{fine}\n\n# 5. Závěrečná ustanovení\nDohoda se řídí českým právem, zejména zákonem č. 89/2012 Sb., občanský zákoník. Měnit ji lze jen písemně. Každá strana dostane jedno vyhotovení.\n\n{place} {date}\n\n\n..............................          ..............................\n{}          {}", one(first), one(second), first.lines().next()?, second.lines().next()?)
    })
}
pub fn privacy(v: &[&str], en: bool) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let yes = |i: usize| at(i) == "yes";
    let (site, owner, mail) = (at(0), at(1), at(2));
    if site.is_empty() || owner.is_empty() || !mail.contains('@') {
        return None;
    }
    let date = when(at(8), en)?;
    let owner = owner.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ");
    let mut out = String::new();
    let mut add = |cs: &str, text: &str| {
        out += if en { text } else { cs };
        out += "\n";
    };
    add(&format!("Zásady ochrany osobních údajů\n\n# Kdo údaje spravuje\nSprávcem osobních údajů na webu {site} je {owner}. Napsat můžeš na {mail}."), &format!("Privacy policy\n\n# Who looks after the data\nThe controller of personal data on {site} is {owner}. Write to {mail}."));
    add("\n# Jaké údaje a proč", "\n# What data and why");
    if yes(3) {
        add("- Kontaktní formulář: jméno, e-mail a text zprávy, abych mohl odpovědět. Právním základem je oprávněný zájem.", "- Contact form: name, email and the message, to be able to answer. The legal basis is legitimate interest.");
    }
    if yes(4) {
        add("- Objednávky: jméno, adresa, kontakt a obsah objednávky, aby šlo smlouvu splnit. Doklady ukládá zákon uchovat po dobu, kterou předepisují daňové a účetní předpisy.", "- Orders: name, address, contact and the content of the order, to fulfil the contract. The law requires keeping invoices for the time set by tax and accounting rules.");
    }
    if yes(5) {
        add("- Novinky e-mailem: e-mailová adresa, jen se souhlasem. Odhlásit se jde odkazem v každé zprávě.", "- Newsletter: email address, only with consent. A link in every message cancels it.");
    }
    if yes(6) {
        add("- Statistika návštěv: stránky, zařízení a přibližné místo, jen se souhlasem v liště cookies.", "- Visit statistics: pages, device and approximate place, only with consent in the cookie bar.");
    }
    add("- Provozní záznamy serveru: IP adresa a čas přístupu kvůli bezpečnosti, nejdéle 30 dní.", "- Server logs: IP address and time of access for security, at most 30 days.");
    let partners = at(7);
    if !partners.is_empty() {
        let list: String = partners.lines().map(|l| format!("- {}\n", l.trim())).collect();
        add(&format!("\n# Komu se údaje předávají\nJen těm, kdo pomáhají web provozovat:\n{}", list.trim_end()), &format!("\n# Who receives the data\nOnly those who help run the site:\n{}", list.trim_end()));
    }
    add(
        &format!("\n# Jak dlouho\nÚdaje zůstávají jen po dobu nutnou k danému účelu, potom se smažou.\n\n# Tvoje práva\nMůžeš chtít přístup ke svým údajům, jejich opravu, výmaz, omezení nebo přenos a můžeš vznést námitku. Udělený souhlas jde kdykoli odvolat. Stačí napsat na {mail}. Stížnost přijímá Úřad pro ochranu osobních údajů, Pplk. Sochora 27, 170 00 Praha 7, uoou.gov.cz.\n\nPlatí od {date}."),
        &format!("\n# How long\nData stay only as long as the purpose needs, then they are deleted.\n\n# Your rights\nYou may ask for access to your data, their correction, deletion, restriction or transfer, and you may object. A given consent can be withdrawn at any time. Write to {mail}. Complaints are handled by the Czech Office for Personal Data Protection, uoou.gov.cz.\n\nValid from {date}."),
    );
    Some(out.trim_end().into())
}
