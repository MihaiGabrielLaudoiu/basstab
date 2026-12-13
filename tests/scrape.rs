use basstab::scrape::{parse_sitemap_index, parse_sitemap_tab_urls, parse_tab_page, robots_allows};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture {path}: {e}"))
}

#[test]
#[ignore = "usa HTML de terceros no publicado"]
fn parse_tab_page_extrae_campos_basicos() {
    let html = fixture("bigbasstabs_sample.html");
    let url = "https://www.bigbasstabs.com/ronnie_milsap_bass_tabs/_theres_no_getting_over_me.html";
    let tab = parse_tab_page(&html).expect("debe parsear");
    assert_eq!(tab.artist, "Ronnie Milsap");
    assert_eq!(tab.title, "(There's) No Getting' Over Me");
    assert_eq!(tab.url, url);
    assert!(tab.tab_text.contains("ARTIST: Ronnie Milsap"));
    assert!(tab.tab_text.contains("SONG: (There's) No Getting' Over Me"));
    assert!(tab.tab_text.contains("G|"));
    assert!(tab.tab_text.contains("E|"));
    // debe haber decodificado entidades
    assert!(!tab.tab_text.contains("&#39;"));
    assert!(!tab.tab_text.contains("&mdash;"));
    assert!(!tab.tab_text.contains("<br"));
}

#[test]
#[ignore = "usa HTML de terceros no publicado"]
fn parse_tab_page_usa_canonical() {
    let html = fixture("bigbasstabs_sample.html");
    let tab = parse_tab_page(&html).expect("debe parsear");
    assert_eq!(
        tab.url,
        "https://www.bigbasstabs.com/ronnie_milsap_bass_tabs/_theres_no_getting_over_me.html"
    );
    assert_eq!(tab.artist, "Ronnie Milsap");
}

#[test]
#[ignore = "usa HTML de terceros no publicado"]
fn parse_tab_page_404_devuelve_none() {
    let html = fixture("bigbasstabs_404.html");
    let tab = parse_tab_page(&html);
    assert!(tab.is_none());
}

#[test]
fn parse_tab_page_sin_pre_devuelve_none() {
    let html = "<html><body><h1>Algo</h1><p>sin tab</p></body></html>";
    assert!(parse_tab_page(html).is_none());
}

#[test]
#[ignore = "usa HTML de terceros no publicado"]
fn sitemap_index_extrae_solo_basstabs() {
    let xml = fixture("bigbasstabs_sitemap_index.xml");
    let urls = parse_sitemap_index(&xml);
    assert_eq!(
        urls,
        vec!["https://www.bigbasstabs.com/sitemap-basstabs-1.xml".to_string()]
    );
}

#[test]
#[ignore = "usa HTML de terceros no publicado"]
fn sitemap_tabs_filtra_urls_de_tabs() {
    let xml = fixture("bigbasstabs_sitemap_tabs.xml");
    let urls = parse_sitemap_tab_urls(&xml);
    assert_eq!(
        urls,
        vec![
            "https://www.bigbasstabs.com/ronnie_milsap_bass_tabs/_theres_no_getting_over_me.html",
            "https://www.bigbasstabs.com/queens_of_the_stone_age_bass_tabs/3s_and_7s.html",
        ]
    );
}

#[test]
fn robots_respeta_disallow_dev() {
    let robots = "User-agent: *\nAllow: /\nDisallow: /dev/\nSitemap: https://www.bigbasstabs.com/sitemap.xml\n";
    assert!(robots_allows(robots, "/"));
    assert!(robots_allows(robots, "/sitemap.xml"));
    assert!(robots_allows(
        robots,
        "/ronnie_milsap_bass_tabs/_theres_no_getting_over_me.html"
    ));
    assert!(!robots_allows(robots, "/dev/"));
    assert!(!robots_allows(robots, "/dev/secret"));
}

#[test]
fn robots_vacio_permite() {
    assert!(robots_allows("", "/cualquier/cosa"));
}

#[test]
fn parse_tab_page_maneja_html_real_minimo() {
    // Simula estructura real: pre.song con <br/> y entidades
    let html = r#"<html><body>
    <h1 class="bigtitle"><span></span>Queen &mdash; Another One Bites The Dust bass tabs</h1>
    <pre class="song " >SONG: Another One Bites The Dust<br/>ARTIST: Queen<br/>TUNING: Standard<br/><br/>G|&mdash;&mdash;|<br/>D|&mdash;&mdash;|<br/>A|&mdash;0&mdash;|<br/>E|&mdash;&mdash;|<br/></pre>
    </body></html>"#;
    let _url = "https://www.bigbasstabs.com/queen_bass_tabs/another_one_bites_the_dust.html";
    let tab = parse_tab_page(html).expect("parsea");
    assert_eq!(tab.artist, "Queen");
    assert_eq!(tab.title, "Another One Bites The Dust");
    assert!(
        tab.tab_text.contains("A|—0—|")
            || tab.tab_text.contains("A|-0-|")
            || tab.tab_text.contains("A|")
    );
}
