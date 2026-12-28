//! Writes the PDF fixtures: invented data in the layout of the real documents.
//! Run in `src-tauri` with `cargo run --example make_pdf_fixtures`.

use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, ObjectId, Stream, dictionary};

/// (x, y, text), in stream order.
type Text = (f32, f32, String);

fn text(x: f32, y: f32, text: &str) -> Text {
    (x, y, text.into())
}

/// ADP draws every word on its own.
fn words(x: f32, y: f32, line: &str) -> Vec<Text> {
    let starts = line.split(' ').scan(0, |at, word| {
        let start = *at;
        *at += word.chars().count() + 1;
        Some((start, word))
    });
    starts
        .map(|(start, word)| text(x + 4.2 * start as f32, y, word))
        .collect()
}

/// `$2 800 00` with its cents at `x`, and the dollars in groups before it.
fn amount(x: f32, y: f32, amount: &str) -> Vec<Text> {
    let groups: Vec<&str> = amount.split(' ').collect();
    let last = groups.len() - 1;
    let place = |(i, group): (usize, &&str)| text(x - 17.6 * (last - i) as f32, y, group);
    groups.iter().enumerate().map(place).collect()
}

fn content(texts: &[Text]) -> Vec<u8> {
    // WinAnsiEncoding is Latin-1 for every character used here.
    let bytes = |s: &str| -> Vec<u8> {
        s.chars()
            .map(|c| u8::try_from(c).expect("a Latin-1 character"))
            .collect()
    };
    let show = |(x, y, s): &Text| {
        let position = [9.0, 0.0, 0.0, 9.0, *x, *y].map(Object::from).to_vec();
        [
            Operation::new("Tm", position),
            Operation::new("Tj", vec![Object::string_literal(bytes(s))]),
        ]
    };
    let operations = [
        vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 1.into()]),
        ],
        texts.iter().flat_map(show).collect(),
        vec![Operation::new("ET", vec![])],
    ]
    .concat();
    Content { operations }.encode().expect("valid operations")
}

/// 16 x 4 pixels, whose data looks like the end of the image.
const INLINE_IMAGE: &[u8] =
    b"\nq 16 0 0 4 500 760 cm BI\n/W 16 /H 4 /BPC 1 /IM true\nID \xffEI Q (\xffEI Q\n";

/// One page per content stream. `form` is drawn on every page, as `/X1`.
fn save(name: &str, pages: Vec<Vec<u8>>, form: Option<Vec<u8>>) {
    let mut document = Document::with_version("1.4");
    let pages_id = document.new_object_id();
    let font = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let fonts = dictionary! { "Font" => dictionary! { "F1" => font } };
    let mut resources = fonts.clone();
    if let Some(form) = form {
        let dictionary = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => fonts,
        };
        let form = document.add_object(Stream::new(dictionary, form));
        resources.set("XObject", dictionary! { "X1" => form });
    }
    let resources = document.add_object(resources);
    let kids: Vec<ObjectId> = pages
        .into_iter()
        .map(|content| {
            let content = document.add_object(Stream::new(dictionary! {}, content));
            document.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "Contents" => content,
                "Resources" => resources,
            })
        })
        .collect();
    document.set_object(
        pages_id,
        dictionary! {
            "Type" => "Pages",
            "Count" => kids.len() as i64,
            "Kids" => kids.into_iter().map(Object::from).collect::<Vec<_>>(),
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        },
    );
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    document.trailer.set("Root", catalog);
    document.compress();
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    document.save(path).expect("the fixture is written");
}

/// (label, this period, year to date) for each deduction.
type Deduction<'a> = (&'a str, &'a str, &'a str);

fn pay_stub(day: &str, gross_to_date: &str, deductions: &[Deduction], notice: &str) {
    let pay_date = format!("03/{day}/2026");
    let row = |(i, (label, period, to_date)): (usize, &Deduction)| {
        let y = 497.3 - 12.0 * i as f32;
        [
            words(94.6, y, label),
            amount(245.8, y, period),
            amount(326.4, y, to_date),
        ]
        .concat()
    };
    let head = [
        words(353.8, 735.8, "Période finissant le:"),
        vec![text(454.6, 735.8, &pay_date)],
        words(353.8, 723.8, "Date de paie:"),
        vec![text(454.6, 723.8, &pay_date)],
        words(351.1, 759.4, "Bulletin de paie"),
        words(371.8, 669.4, "JANE DOE"),
        words(99.6, 735.8, "NORTHWIND CORP"),
        words(195.4, 600.0, "Cette période"),
        words(262.6, 600.0, "Cumuls à ce jour"),
        words(453.6, 588.0, "Cette période"),
        words(511.7, 588.0, "Cumuls à ce jour"),
        words(20.9, 587.3, "RÉGULIERS"),
        amount(245.8, 587.3, "2 800 00"),
        amount(326.4, 587.3, gross_to_date),
    ]
    .concat();
    let body = [
        words(94.6, 539.3, "Paie brute"),
        amount(245.8, 539.3, "$2 800 00"),
        amount(326.4, 539.3, gross_to_date),
        // An employer contribution on the first deduction's row: a taxable benefit.
        words(354.0, 497.3, "RPDB%%"),
        amount(500.2, 497.3, "21 00"),
        amount(575.8, 497.3, "63 00"),
        words(354.0, 456.2, notice),
        deductions.iter().enumerate().flat_map(row).collect(),
        words(94.6, 341.3, "Paie nette"),
        amount(245.8, 341.3, "$1 850 00"),
        words(94.6, 329.3, "DEPOT 1"),
        amount(245.8, 329.3, "-1 850 00"),
        words(94.6, 311.3, "Chèque net"),
        amount(245.8, 311.3, "$0 00"),
    ]
    .concat();
    let page = [
        &content(&head)[..],
        INLINE_IMAGE,
        &content(&body)[..],
        b"\n/X1 Do",
    ]
    .concat();
    let form = content(&words(542.2, 244.6, "ADP, Inc."));
    save(
        &format!("Pay Date 2026-03-{day}.pdf"),
        vec![page],
        Some(form),
    );
}

/// A row of the statement's table: the label, then numbers at their columns.
fn table_row(y: f32, label: &str, numbers: &[(f32, &str)]) -> Vec<Text> {
    let numbers = numbers.iter().map(|(x, number)| text(*x, y, number));
    std::iter::once(text(54.0, y, label))
        .chain(numbers)
        .collect()
}

fn table_head(continued: bool) -> Vec<Text> {
    let suite = |x, y| continued.then(|| text(x, y, "(suite)"));
    [
        Some(text(54.0, 613.3, "Sommaire de vos transactions par fonds")),
        suite(321.5, 613.3),
        Some(text(54.0, 583.7, "Description")),
        Some(text(324.2, 593.3, "Coût")),
        Some(text(304.2, 583.7, "moyen ($)")),
        Some(text(393.1, 593.3, "Valeur")),
        Some(text(376.2, 583.7, "unitaire ($)")),
        Some(text(460.8, 593.3, "Nombre")),
        Some(text(460.3, 583.7, "de parts")),
        Some(text(532.5, 583.7, "Montant ($)")),
        Some(text(54.0, 564.7, "Portefeuilles de fonds")),
        suite(180.9, 564.7),
        Some(text(54.0, 554.0, "Fonds Exemple 2060")),
        suite(224.2, 554.0),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn statement() {
    let page_head = |number: &str| {
        vec![
            text(161.1, 757.6, "Votre relevé pour la période du"),
            text(295.7, 757.6, "1"),
            text(300.5, 761.8, "er"),
            text(306.0, 757.6, " mars 2026 au 31 mars 2026"),
            text(493.9, 758.6, "Page "),
            text(515.0, 758.6, number),
        ]
    };
    let opening = |cost, price, units, amount| {
        [
            vec![
                text(54.0, 541.3, "Solde d'ouverture au 1"),
                text(139.9, 544.6, "er"),
                text(144.9, 541.3, " mars 2026"),
            ],
            vec![
                text(313.0, 542.0, cost),
                text(388.6, 542.0, price),
                text(450.9, 542.0, units),
                text(541.8, 542.0, amount),
            ],
        ]
        .concat()
    };
    let closing = |y, cost, price, units, amount| {
        [
            table_row(
                y,
                "Solde de clôture au 31 mars 2026",
                &[
                    (302.1, cost),
                    (377.7, price),
                    (446.1, units),
                    (530.0, amount),
                ],
            ),
            vec![text(
                104.4,
                y - 17.0,
                "Pourcentage de vos investissements : 100,00 %",
            )],
        ]
        .concat()
    };
    let cover = [
        page_head("1"),
        vec![
            text(371.0, 700.0, "JANE DOE"),
            text(371.0, 600.0, "Site Web :  desjardins.com/participant"),
        ],
    ]
    .concat();
    let grsp = [
        page_head("2"),
        vec![
            text(54.0, 684.2, "Votre Régime enregistré d'épargne-"),
            text(54.0, 664.2, "retraite"),
        ],
        table_head(false),
        opening("11,2500", "13,5000", "1 000,0000", "13 500,00"),
        table_row(
            528.4,
            "Cotisations salariales",
            &[(462.0, "40,0000"), (552.9, "560,00")],
        ),
    ]
    .concat();
    // On continued pages, the plan's heading comes last in the stream.
    let grsp_continued = [
        page_head("3"),
        table_head(true),
        table_row(
            542.0,
            "Frais d'administration et de gestion",
            &[(463.8, "-0,2500"), (559.2, "-3,50")],
        ),
        table_row(528.4, "Changement de la valeur", &[(552.9, "500,00")]),
        closing(515.4, "12,0800 $", "14,0000 $", "1 039,7500", "14 556,50 $"),
        vec![
            text(54.0, 654.8, "Votre Régime enregistré d'épargne-retraite"),
            text(384.0, 654.8, "(suite)"),
        ],
    ]
    .concat();
    let dpsp = [
        page_head("4"),
        vec![
            text(54.0, 684.2, "Votre Régime de participation "),
            text(54.0, 664.2, "différée aux bénéfices"),
        ],
        table_head(false),
        opening("11,2500", "13,5000", "50,0000", "675,00"),
        table_row(
            528.4,
            "Cotisations patronales",
            &[(466.5, "1,5000"), (557.4, "21,00")],
        ),
        table_row(
            515.4,
            "Frais d'administration et de gestion",
            &[(463.8, "-0,1000"), (559.2, "-1,40")],
        ),
        table_row(502.4, "Changement de la valeur", &[(552.9, "25,00")]),
        closing(488.8, "12,0600 $", "14,0000 $", "51,4000", "719,60 $"),
    ]
    .concat();
    let pages = [cover, grsp, grsp_continued, dpsp];
    save(
        "desjardins-2026-03.pdf",
        pages.iter().map(|page| content(page)).collect(),
        None,
    );
}

fn main() {
    pay_stub(
        "02",
        "14 000 00",
        &[
            ("Impôt fédéral", "-230 00", "1 150 00"),
            ("Assurance-emploi", "-35 00", "175 00"),
            ("Régime de rentes du Qué", "-150 00", "750 00"),
            ("R Q d'assur parentale", "-13 00", "65 00"),
            ("Impôt Québec", "-192 00", "960 00"),
            ("ASSUR VIE", "-10 00", "50 00"),
            ("STATIONNEMENT", "-40 00", "200 00"),
            ("REER %", "-280 00", "1 400 00"),
        ],
        "",
    );
    pay_stub(
        "16",
        "16 800 00",
        &[
            ("Impôt fédéral", "-230 00", "1 380 00"),
            ("RRQ Supplémentaire", "-150 00", "150 00"),
            ("R Q d'assur parentale", "-13 00", "78 00"),
            ("Impôt Québec", "-227 00", "1 187 00"),
            // Nothing this time: only the year to date.
            ("Assurance-emploi", "", "175 00"),
            ("ASSUR VIE", "-10 00", "60 00"),
            ("STATIONNEMENT", "-40 00", "240 00"),
            ("REER %", "-280 00", "1 680 00"),
        ],
        "Vous avez atteint la limite annuelle à l'assurance-emploi.",
    );
    statement();
}
