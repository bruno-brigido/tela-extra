//! Janela do servidor.
use crate::atualiza::{self, Estado, Mudanca};
use crate::comum::*;
use crate::monitor::{self, Driver};
use eframe::egui::*;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// Cores do tema em uso.
struct Paleta { fundo: Color32, cartao: Color32, borda: Color32, texto: Color32, fraco: Color32, destaque: Color32, erro: Color32, controle: Color32, passando: Color32, apertado: Color32 }
const fn c(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }
static ESCURO: Paleta = Paleta { fundo: c(20, 24, 29), cartao: c(31, 37, 44), borda: c(52, 61, 71), texto: c(233, 237, 241), fraco: c(160, 171, 182), destaque: c(255, 178, 36), erro: c(255, 138, 122), controle: c(44, 52, 61), passando: c(56, 66, 77), apertado: c(66, 77, 89) };
static CLARA: Paleta = Paleta { fundo: c(240, 243, 246), cartao: c(255, 255, 255), borda: c(198, 206, 214), texto: c(27, 33, 40), fraco: c(84, 96, 108), destaque: c(148, 88, 0), erro: c(178, 38, 24), controle: c(233, 237, 241), passando: c(221, 227, 233), apertado: c(207, 215, 223) };
/// Botão principal: âmbar com texto escuro nos dois temas.
const BOTAO: Color32 = c(255, 178, 36);
const SOBRE: Color32 = c(20, 24, 29);
static CLARO: AtomicBool = AtomicBool::new(false);
fn cor() -> &'static Paleta { if CLARO.load(SeqCst) { &CLARA } else { &ESCURO } }

pub struct Janela { menu: bool, novidades: bool, atualizou: bool, ips: Vec<String>, vista: Option<Instant>, pedidos: usize, pub falha: Option<String> }

pub fn estilo(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for (n, a) in [("segoe", "segoeui.ttf"), ("segoesb", "seguisb.ttf")] {
        if let Ok(b) = std::fs::read(format!("{dir}\\Fonts\\{a}")) { f.font_data.insert(n.into(), FontData::from_owned(b).into()); }
    }
    if f.font_data.contains_key("segoe") { f.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "segoe".into()); }
    let forte = if f.font_data.contains_key("segoesb") { vec!["segoesb".into()] } else { vec![] };
    let mut l: Vec<String> = forte;
    l.extend(f.families[&FontFamily::Proportional].clone());
    f.families.insert(FontFamily::Name("forte".into()), l);
    ctx.set_fonts(f);
    aplicar_tema(ctx, trava(&app().cfg).claro);
}

pub fn aplicar_tema(ctx: &Context, claro: bool) {
    CLARO.store(claro, SeqCst);
    ctx.set_theme(if claro { Theme::Light } else { Theme::Dark });
    // a barra de título acompanha
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(if claro { SystemTheme::Light } else { SystemTheme::Dark }));
    ctx.style_mut_of(if claro { Theme::Light } else { Theme::Dark }, |s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        let v = &mut s.visuals;
        v.panel_fill = cor().fundo;
        v.window_fill = cor().cartao;
        v.extreme_bg_color = cor().fundo;
        v.override_text_color = Some(cor().texto);
        v.hyperlink_color = cor().destaque;
        v.selection.bg_fill = cor().destaque.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.5_f32, cor().destaque);
        for (w, c) in [(&mut v.widgets.inactive, cor().controle), (&mut v.widgets.hovered, cor().passando), (&mut v.widgets.active, cor().apertado), (&mut v.widgets.open, cor().passando)] {
            w.bg_fill = c;
            w.weak_bg_fill = c;
            w.bg_stroke = Stroke::new(1.0_f32, cor().borda);
            w.corner_radius = CornerRadius::same(7);
            w.expansion = 0.0;
        }
    });
}

fn forte(t: impl Into<String>, s: f32) -> RichText { RichText::new(t).font(FontId::new(s, FontFamily::Name("forte".into()))) }
fn fraco(t: impl Into<String>) -> RichText { RichText::new(t).color(cor().fraco) }
fn principal(ui: &mut Ui, t: &str, on: bool) -> bool {
    ui.add_enabled(on, Button::new(forte(t, 14.5).color(SOBRE)).fill(BOTAO).stroke(Stroke::NONE)).clicked()
}
fn cartao(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    Frame::new().fill(cor().cartao).corner_radius(10).inner_margin(Margin::same(14)).show(ui, |ui| { ui.set_width(ui.available_width()); f(ui) });
    ui.add_space(4.0);
}
fn titulo(ui: &mut Ui, t: &str) { ui.add_space(12.0); ui.label(forte(t, 16.0)); ui.add_space(2.0); }

fn ips() -> Vec<String> {
    // Endereço da rota padrão e demais IPv4 privados desta máquina.
    let mut v = vec![];
    if let Ok(s) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if s.connect("192.0.2.1:9").is_ok() { if let Ok(a) = s.local_addr() { v.push(a.ip().to_string()); } }
    }
    use std::net::ToSocketAddrs;
    if let Ok(a) = (crate::rede::nome_pc().as_str(), 0).to_socket_addrs() {
        for x in a { if x.is_ipv4() && !x.ip().is_loopback() && !x.ip().to_string().starts_with("169.254") { let s = x.ip().to_string(); if !v.contains(&s) { v.push(s); } } }
    }
    v.retain(|x| x != "0.0.0.0" && x != "127.0.0.1");
    v
}

impl Janela {
    pub fn nova(falha: Option<String>, atualizou: bool) -> Self { Janela { menu: false, novidades: atualizou, atualizou, ips: vec![], vista: None, pedidos: 0, falha } }

    fn driver(&self, ui: &mut Ui) {
        if trava(&app().cfg).espelhar { return; }
        let d = *trava(&app().driver);
        let ocupado = app().driver_ocupado.load(SeqCst);
        let (t, botao) = match d {
            Driver::Ok => return,
            Driver::Ausente => ("Falta o driver do monitor virtual. É ele que faz o Windows enxergar o aparelho como um monitor de verdade. O programa baixa o driver assinado do site da Parsec e instala.", true),
            Driver::Desativado => ("O driver do monitor virtual está desativado. Ative “Parsec Virtual Display Adapter” no Gerenciador de Dispositivos.", false),
            Driver::Reiniciar => ("Reinicie o computador para concluir a instalação do driver do monitor virtual.", false),
            Driver::Problema(_) => ("O driver do monitor virtual está com problema. Tente instalar de novo ou reinicie o computador.", true),
        };
        cartao(ui, |ui| {
            ui.label(t);
            if botao {
                ui.horizontal(|ui| {
                    if principal(ui, if ocupado { "Instalando…" } else { "Instalar driver" }, !ocupado) {
                        app().driver_ocupado.store(true, SeqCst);
                        std::thread::spawn(|| {
                            if let Err(e) = monitor::instalar_driver() { log(format!("driver: {e}")); *trava(&app().erro) = Some(e.to_string()); }
                            *trava(&app().driver) = monitor::estado_driver();
                            app().driver_ocupado.store(false, SeqCst);
                            redesenhar();
                        });
                    }
                    if ocupado { ui.spinner(); }
                });
            }
        });
    }
}

/// Três linhas desenhadas (a fonte pode não ter o símbolo).
fn botao_menu(ui: &mut Ui, dica: &str) -> bool {
    let (r, re) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    if re.hovered() || re.has_focus() { ui.painter().rect_filled(r, 7.0, cor().controle); }
    for d in [-6.0_f32, 0.0, 6.0] { ui.painter().hline(r.center().x - 9.0..=r.center().x + 9.0, r.center().y + d, Stroke::new(2.0_f32, cor().texto)); }
    re.on_hover_text(dica).clicked()
}

fn mudancas(ui: &mut Ui, l: &[Mudanca]) {
    for m in l {
        ui.label(forte(format!("Versão {}", m.versao), 15.5));
        ui.label(fraco(&m.data));
        for i in &m.itens {
            let t = match i.tipo.as_str() { "novo" => "Novo", "corrigido" => "Corrigido", _ => "Mudou" };
            ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(forte(format!("{t}:"), 14.5).color(cor().destaque));
                ui.label(&i.texto);
            });
            });
        }
        ui.add_space(10.0);
    }
}

impl Janela {
    fn atualizacao(&mut self, ui: &mut Ui) {
        let e = atualiza::estado();
        match &e {
            Estado::Procurando => { ui.horizontal(|ui| { ui.spinner(); ui.label("Procurando…"); }); return; }
            Estado::Baixando(p) => { ui.label("Baixando a atualização…"); ui.add(ProgressBar::new(*p as f32 / 100.0).text(RichText::new(format!("{p}%")).color(SOBRE)).fill(BOTAO)); return; }
            Estado::Fechar => { ui.label("Instalando. O programa vai reabrir sozinho."); return; }
            Estado::Disponivel(m) => {
                ui.add_space(4.0);
                ui.label(forte("Há uma versão nova", 15.5));
                mudancas(ui, m);
                if principal(ui, "Atualizar agora", true) { atualiza::instalar(); }
                ui.label(fraco("O programa fecha, atualiza e reabre. Os aparelhos conectados voltam em seguida."));
                return;
            }
            Estado::EmDia => { ui.label("Você já está na versão mais nova."); }
            Estado::Falha(t) => { ui.colored_label(cor().erro, t); }
            Estado::Parado => {}
        }
        if ui.button("Procurar atualização").clicked() { atualiza::procurar(); }
    }

    fn historico(&mut self, ctx: &Context) {
        let t = ctx.screen_rect();
        Area::new(Id::new("historico")).order(Order::Foreground).fixed_pos(t.min).show(ctx, |ui| {
            Frame::new().fill(cor().fundo).inner_margin(Margin::symmetric(22, 18)).show(ui, |ui| {
                ui.set_width(t.width() - 44.0);
                ui.set_height(t.height() - 36.0);
                ui.label(forte(if self.atualizou { format!("Atualizado para a versão {}", atualiza::VERSAO) } else { "Histórico de alterações".into() }, 22.0));
                ui.add_space(8.0);
                ScrollArea::vertical().max_height(t.height() - 130.0).auto_shrink([false, false]).show(ui, |ui| mudancas(ui, atualiza::historico()));
                ui.add_space(8.0);
                if principal(ui, "Fechar", true) || ctx.input(|i| i.key_pressed(Key::Escape)) { self.novidades = false; self.atualizou = false; }
            });
        });
    }

    /// Menu lateral com as configurações, por cima da tela principal.
    fn lateral(&mut self, ctx: &Context) {
        let t = ctx.screen_rect();
        let fora = Area::new(Id::new("sombra")).order(Order::Middle).fixed_pos(t.min).show(ctx, |ui| {
            let (r, re) = ui.allocate_exact_size(t.size(), Sense::click());
            ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(150));
            re.clicked()
        }).inner;
        let mut fechar = fora && !ctx.memory(|m| m.any_popup_open()) || ctx.input(|i| i.key_pressed(Key::Escape));
        Area::new(Id::new("lateral")).order(Order::Foreground).fixed_pos(t.min).show(ctx, |ui| {
            Frame::new().fill(cor().cartao).inner_margin(Margin::symmetric(18, 14)).show(ui, |ui| {
                ui.set_width(300.0);
                ui.set_height(t.height() - 28.0);
                ui.horizontal(|ui| {
                    if botao_menu(ui, "Fechar configurações") { fechar = true; }
                    ui.label(forte("Configurações", 20.0));
                });
                ui.add_space(12.0);
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut c = trava(&app().cfg).clone();
                let antes = (c.espelhar, c.qualidade, c.fps, c.abrir_no_cabo, c.aparelhos.len(), c.claro);
                {
                    ui.label("Aparência");
                    ui.horizontal(|ui| {
                        for (v, t) in [(false, "Modo escuro"), (true, "Modo claro")] {
                            let on = c.claro == v;
                            let mut b = Button::new(if on { forte(t, 14.5).color(SOBRE) } else { RichText::new(t) }).min_size(vec2(141.0, 32.0));
                            if on { b = b.fill(BOTAO).stroke(Stroke::NONE); }
                            if ui.add(b).clicked() { c.claro = v; }
                        }
                    });
                    ui.add_space(8.0);
                    ui.label("O aparelho mostra");
                    ComboBox::from_id_salt("modo").width(290.0).selected_text(if c.espelhar { "Cópia da tela principal" } else { "Mais espaço (monitor extra)" }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut c.espelhar, false, "Mais espaço (monitor extra)");
                        ui.selectable_value(&mut c.espelhar, true, "Cópia da tela principal");
                    });
                    ui.add_space(8.0);
                    ui.label("Qualidade da imagem");
                    let qs = ["Automática", "Economizar rede", "Máxima"];
                    ComboBox::from_id_salt("qual").width(290.0).selected_text(qs[c.qualidade.min(2) as usize]).show_ui(ui, |ui| for (k, q) in qs.iter().enumerate() { ui.selectable_value(&mut c.qualidade, k as u8, *q); });
                    ui.add_space(8.0);
                    ui.label("Limite de quadros");
                    ComboBox::from_id_salt("fps").width(290.0).selected_text(format!("{} por segundo", c.fps)).show_ui(ui, |ui| for f in [30, 60, 120] { ui.selectable_value(&mut c.fps, f, format!("{f} por segundo")); });
                    ui.add_space(8.0);
                }
                ui.checkbox(&mut c.abrir_no_cabo, "Começar sozinho ao conectar o cabo USB");
                if !c.aparelhos.is_empty() {
                    CollapsingHeader::new(format!("Aparelhos autorizados ({})", c.aparelhos.len())).show(ui, |ui| {
                        let mut tirar = None;
                        for (k, a) in &c.aparelhos {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} ({} × {})", a.nome, a.largura, a.altura));
                                if ui.button("Remover").clicked() { tirar = Some(k.clone()); }
                            });
                        }
                        if let Some(k) = tirar { c.aparelhos.remove(&k); }
                    });
                }
                if antes != (c.espelhar, c.qualidade, c.fps, c.abrir_no_cabo, c.aparelhos.len(), c.claro) {
                    {
                        let mut g = trava(&app().cfg);
                        (g.espelhar, g.qualidade, g.fps, g.abrir_no_cabo, g.claro) = (c.espelhar, c.qualidade, c.fps, c.abrir_no_cabo, c.claro);
                        g.aparelhos.retain(|k, _| c.aparelhos.contains_key(k));
                    }
                    salvar_config();
                    if antes.5 != c.claro { aplicar_tema(ctx, c.claro); }
                    // Troca entre monitor extra e cópia vale na próxima conexão; o aplicativo reconecta sozinho.
                    if antes.0 != c.espelhar { crate::rede::reconectar_todos(); }
                }
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if ui.link(RichText::new("Abrir registro").color(cor().destaque)).clicked() { abrir_shell(&pasta().join("registro.txt").to_string_lossy()); }
                });
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(forte("Atualização", 16.0));
                ui.label(fraco(format!("Versão instalada: {}", atualiza::VERSAO)));
                self.atualizacao(ui);
                if ui.button("Ver histórico de alterações").clicked() { self.novidades = true; self.atualizou = false; fechar = true; }
                ui.add_space(10.0);
                });
            });
        });
        if fechar { self.menu = false; }
    }
}

impl eframe::App for Janela {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self.vista.map(|v| v.elapsed() > Duration::from_secs(3)).unwrap_or(true) {
            self.vista = Some(Instant::now());
            self.ips = ips();
            if !app().driver_ocupado.load(SeqCst) { *trava(&app().driver) = monitor::estado_driver(); }
        }
        ctx.request_repaint_after(Duration::from_secs(3));
        let pedidos = trava(&app().pedidos).clone();
        if pedidos.len() > self.pedidos {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Critical));
        }
        self.pedidos = pedidos.len();

        CentralPanel::default().frame(Frame::new().fill(cor().fundo).inner_margin(Margin::symmetric(18, 14))).show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    if botao_menu(ui, "Abrir configurações") { self.menu = true; }
                    ui.label(forte("Tela Extra", 24.0));
                });
                ui.label(fraco("Use o celular ou tablet Android como monitor deste computador."));
                ui.add_space(8.0);
                if let Some(f) = &self.falha { cartao(ui, |ui| { ui.colored_label(cor().erro, f); }); }
                let erro = trava(&app().erro).clone();
                if let Some(e) = erro {
                    cartao(ui, |ui| {
                        ui.colored_label(cor().erro, e);
                        if ui.button("Fechar aviso").clicked() { *trava(&app().erro) = None; }
                    });
                }
                for p in &pedidos {
                    cartao(ui, |ui| {
                        ui.label(forte(format!("{} quer ser um monitor", p.nome), 16.0));
                        ui.label(fraco(format!("{}, {}. Confira se o código é o mesmo no aparelho:", p.modelo, if p.cabo { "pelo cabo USB" } else { "pelo Wi-Fi" })));
                        ui.label(forte(&p.codigo, 28.0).color(cor().destaque));
                        ui.horizontal(|ui| {
                            if principal(ui, "Permitir", true) { *trava(&p.resposta) = Some(true); }
                            if ui.button("Recusar").clicked() { *trava(&p.resposta) = Some(false); }
                        });
                    });
                }
                self.driver(ui);

                let ss = trava(&app().sessoes).clone();
                if !ss.is_empty() { titulo(ui, "Monitores em uso"); }
                let espelhar = trava(&app().cfg).espelhar;
                for s in ss {
                    let i = trava(&s.info).clone();
                    cartao(ui, |ui| {
                        ui.label(forte(&s.nome, 16.0));
                        let via = if s.cabo { "Cabo USB" } else { "Wi-Fi" };
                        if i.w == 0 { ui.label(fraco(format!("{via}. {}", i.situacao))); } else {
                            ui.label(format!("{} × {}, {} Hz", i.w, i.h, i.hz));
                            ui.label(fraco(format!("{via}, {:.0} quadros/s agora, {}", i.fps, i.codificador)));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Resolução e posição no Windows").clicked() { abrir_shell("ms-settings:display"); }
                            if !espelhar && i.w > 0 {
                                if ui.button("Resolução do aparelho").clicked() { *trava(&s.comando) = Comando::Nativa; }
                                if ui.button(if i.w > i.h { "Usar em pé" } else { "Usar deitado" }).clicked() { *trava(&s.comando) = Comando::Girar; }
                            }
                            if ui.button("Desconectar").clicked() { *trava(&s.comando) = Comando::Desconectar; }
                        });
                    });
                }

                titulo(ui, "Conectar por cabo USB");
                let us = trava(&app().usb).clone();
                if us.is_empty() {
                    ui.label(fraco("No aparelho, ative a Depuração USB (Configurações > Opções do desenvolvedor) e conecte o cabo. Ele aparece aqui."));
                }
                for u in us {
                    cartao(ui, |ui| {
                        ui.label(forte(&u.nome, 15.5));
                        match &u.estado {
                            EstadoUsb::Autorizar => { ui.label("Desbloqueie o aparelho e toque em Permitir na pergunta sobre depuração USB."); }
                            EstadoUsb::SemApp => {
                                ui.label(fraco("O aplicativo Tela Extra ainda não está neste aparelho."));
                                if principal(ui, "Instalar aplicativo", true) { crate::usb::instalar(&u.serie); }
                            }
                            EstadoUsb::Antigo => {
                                ui.label(fraco("O aplicativo deste aparelho é de uma versão anterior."));
                                if principal(ui, "Atualizar aplicativo", true) { crate::usb::instalar(&u.serie); }
                            }
                            EstadoUsb::Instalando => { ui.horizontal(|ui| { ui.spinner(); ui.label("Instalando… Se o aparelho perguntar, permita."); }); }
                            EstadoUsb::Pronto => { if ui.button("Usar como monitor").clicked() { crate::usb::abrir(&u.serie); } }
                            EstadoUsb::Erro(e) => { ui.colored_label(cor().erro, e); }
                        }
                    });
                }

                titulo(ui, "Conectar por Wi-Fi");
                ui.label(fraco("Com os dois na mesma rede, abra o Tela Extra no aparelho e toque neste computador."));
                if self.ips.is_empty() { ui.colored_label(cor().erro, "Este computador está sem rede."); } else {
                    ui.horizontal_wrapped(|ui| { ui.label("IP deste computador:"); ui.label(forte(self.ips.join("  ou  "), 15.0)); });
                }

            });
        });
        if self.menu { self.lateral(ctx); }
        if self.novidades { self.historico(ctx); }
        if atualiza::estado() == Estado::Fechar { ctx.send_viewport_cmd(ViewportCommand::Close); }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        app().saindo.store(true, SeqCst);
        let ini = Instant::now();
        while !trava(&app().sessoes).is_empty() && ini.elapsed() < Duration::from_millis(1500) { std::thread::sleep(Duration::from_millis(50)); }
        crate::usb::encerrar();
        std::process::exit(0); // o driver remove os monitores sozinho em cerca de 1 s
    }
}

fn abrir_shell(o: &str) {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    unsafe { ShellExecuteW(None, w!("open"), PCWSTR(largo(o).as_ptr()), None, None, SW_SHOWNORMAL); }
}
