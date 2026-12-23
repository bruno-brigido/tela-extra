package br.com.brigido.telaextra;

import android.app.Activity;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Point;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.content.res.ColorStateList;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.widget.Button;
import android.widget.CompoundButton;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Switch;
import android.widget.TextView;

import java.util.LinkedHashMap;
import java.util.Map;

/** Tela inicial: lista os computadores encontrados e as opções. */
public class MainActivity extends Activity implements Busca.Ouvinte {
    static final int TEXTO = 0xFFE9EDF1, FRACO = 0xFF9AA5B1, AMBAR = 0xFFFFB224, CARTAO = 0xFF1F252C, FUNDO = 0xFF14181D;

    private FrameLayout raiz;
    private LinearLayout ligado, listaCabo, listaWifi;
    private TextView titCabo;
    private View sombra, gaveta;
    private boolean menuAberto;
    private String mostrado = "";
    private final Handler relogio = new Handler(Looper.getMainLooper());
    private final Runnable confere = new Runnable() {
        @Override public void run() { desenhar(); relogio.postDelayed(this, 1000); }
    };
    private Busca busca;
    private boolean cabo;
    private final Map<String, String[]> pcs = new LinkedHashMap<String, String[]>(); // ip -> {nome, instante}

    @SuppressWarnings("deprecation")
    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        final SharedPreferences p = getSharedPreferences("cfg", MODE_PRIVATE);

        raiz = new FrameLayout(this);
        raiz.setBackgroundColor(FUNDO);

        // ---- tela principal: só conexão
        LinearLayout tela = new LinearLayout(this);
        tela.setOrientation(LinearLayout.VERTICAL);
        LinearLayout barra = new LinearLayout(this);
        barra.setGravity(Gravity.CENTER_VERTICAL);
        barra.setPadding(dp(8), dp(8), dp(16), dp(8));
        barra.addView(botaoMenu("Abrir configurações", true), new LinearLayout.LayoutParams(dp(48), dp(48)));
        TextView nome = texto("Tela Extra", 22, TEXTO, true);
        nome.setPadding(dp(8), 0, 0, 0);
        barra.addView(nome);
        tela.addView(barra);

        ScrollView rolagem = new ScrollView(this);
        rolagem.setFillViewport(true);
        LinearLayout fora = new LinearLayout(this);
        fora.setGravity(Gravity.CENTER_HORIZONTAL);
        rolagem.addView(fora, new ScrollView.LayoutParams(-1, -2));
        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setPadding(dp(24), dp(12), dp(24), dp(28));
        int larg = Math.min(getResources().getDisplayMetrics().widthPixels, getResources().getDisplayMetrics().heightPixels);
        fora.addView(col, new LinearLayout.LayoutParams(Math.min(larg, dp(560)), -2));
        tela.addView(rolagem, new LinearLayout.LayoutParams(-1, 0, 1));
        raiz.addView(tela, new FrameLayout.LayoutParams(-1, -1));

        ligado = coluna();
        col.addView(ligado);
        titCabo = texto("Conectar por cabo USB", 17, TEXTO, true);
        titCabo.setPadding(0, dp(12), 0, 0);
        col.addView(titCabo);
        listaCabo = coluna();
        col.addView(listaCabo, new LinearLayout.LayoutParams(-1, -2));
        TextView w = texto("Conectar por Wi-Fi", 17, TEXTO, true);
        w.setPadding(0, dp(28), 0, 0);
        col.addView(w);
        listaWifi = coluna();
        col.addView(listaWifi, new LinearLayout.LayoutParams(-1, -2));

        TextView m = texto("Não apareceu? Digite o IP que está na janela do computador:", 15, FRACO, false);
        m.setPadding(0, dp(20), 0, 0);
        col.addView(m);
        LinearLayout linha = new LinearLayout(this);
        linha.setGravity(Gravity.CENTER_VERTICAL);
        final EditText ip = new EditText(this);
        ip.setHint("192.168.0.10");
        ip.setHintTextColor(0xFF7C8793);
        ip.setTextColor(TEXTO);
        ip.setSingleLine(true);
        ip.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        ip.setImeOptions(EditorInfo.IME_ACTION_GO | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        ip.setText(p.getString("ip", ""));
        linha.addView(ip, new LinearLayout.LayoutParams(0, -2, 1));
        final Button ir = botao("Conectar", false);
        ir.setOnClickListener(new View.OnClickListener() {
            @Override public void onClick(View v) {
                String s = ip.getText().toString().trim();
                if (s.length() == 0) { ip.setError("Digite o IP que aparece no Tela Extra do Windows"); return; }
                p.edit().putString("ip", s).apply();
                abrir(s);
            }
        });
        ip.setOnEditorActionListener(new TextView.OnEditorActionListener() {
            @Override public boolean onEditorAction(TextView v, int a, KeyEvent e) { ir.performClick(); return true; }
        });
        linha.addView(ir);
        col.addView(linha);

        // ---- menu lateral: configurações
        sombra = new View(this);
        sombra.setBackgroundColor(0x99000000);
        sombra.setVisibility(View.GONE);
        sombra.setOnClickListener(new View.OnClickListener() { @Override public void onClick(View v) { menu(false); } });
        raiz.addView(sombra, new FrameLayout.LayoutParams(-1, -1));
        ScrollView rolaMenu = new ScrollView(this);
        rolaMenu.setBackgroundColor(CARTAO);
        rolaMenu.setClickable(true);
        rolaMenu.setVisibility(View.GONE);
        gaveta = rolaMenu;
        LinearLayout g = coluna();
        g.setPadding(dp(8), dp(8), dp(20), dp(24));
        LinearLayout topo = new LinearLayout(this);
        topo.setGravity(Gravity.CENTER_VERTICAL);
        topo.addView(botaoMenu("Fechar configurações", false), new LinearLayout.LayoutParams(dp(48), dp(48)));
        TextView tc = texto("Configurações", 20, TEXTO, true);
        tc.setPadding(dp(8), 0, 0, 0);
        topo.addView(tc);
        g.addView(topo);
        LinearLayout ops = coluna();
        ops.setPadding(dp(16), dp(8), 0, 0);
        ops.addView(chave(p, "toque", "Controlar o Windows pelo toque"));
        ops.addView(chave(p, "acesa", "Manter a tela ligada durante o uso"));
        ops.addView(chave(p, "cabo", "Começar sozinho quando o computador chamar pelo cabo"));
        Point t = new Point();
        getWindowManager().getDefaultDisplay().getRealSize(t);
        TextView info = texto("Tela deste aparelho: " + Math.max(t.x, t.y) + " × " + Math.min(t.x, t.y) + "\nVersão instalada: " + Atualizacao.versao(this), 14, FRACO, false);
        info.setPadding(0, dp(24), 0, 0);
        ops.addView(info);
        final TextView situacao = texto("", 14, TEXTO, false);
        final Button procurar = botao("Procurar atualização", true);
        final Atualizacao at = new Atualizacao(this, new Atualizacao.Aviso() {
            @Override public void texto(String s, boolean ocupado) {
                situacao.setText(s);
                situacao.setVisibility(View.VISIBLE);
                procurar.setEnabled(!ocupado);
            }
        });
        procurar.setOnClickListener(new View.OnClickListener() { @Override public void onClick(View v) { at.procurar(); } });
        LinearLayout.LayoutParams lb = new LinearLayout.LayoutParams(-1, -2);
        lb.topMargin = dp(12);
        ops.addView(procurar, lb);
        situacao.setPadding(dp(4), dp(4), 0, dp(8));
        situacao.setVisibility(View.GONE);
        ops.addView(situacao);
        Button hist = botao("Histórico de alterações", false);
        hist.setOnClickListener(new View.OnClickListener() { @Override public void onClick(View v) { Atualizacao.historico(MainActivity.this); } });
        ops.addView(hist, new LinearLayout.LayoutParams(-1, -2));
        g.addView(ops);
        rolaMenu.addView(g, new ScrollView.LayoutParams(-1, -2));
        raiz.addView(gaveta, new FrameLayout.LayoutParams(Math.min(dp(320), larg * 85 / 100), -1, Gravity.LEFT));

        final LinearLayout ft = tela;
        raiz.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
            @Override public WindowInsets onApplyWindowInsets(View v, WindowInsets i) {
                ft.setPadding(i.getSystemWindowInsetLeft(), i.getSystemWindowInsetTop(), i.getSystemWindowInsetRight(), i.getSystemWindowInsetBottom());
                gaveta.setPadding(i.getSystemWindowInsetLeft(), i.getSystemWindowInsetTop(), 0, i.getSystemWindowInsetBottom());
                return i;
            }
        });
        setContentView(raiz);
        intencao(getIntent());
    }

    private LinearLayout coluna() {
        LinearLayout l = new LinearLayout(this);
        l.setOrientation(LinearLayout.VERTICAL);
        return l;
    }

    private View botaoMenu(String descricao, final boolean abre) {
        ImageButton b = new ImageButton(this);
        b.setImageResource(R.drawable.menu);
        b.setBackground(new RippleDrawable(ColorStateList.valueOf(0x40FFFFFF), null, null));
        b.setContentDescription(descricao);
        b.setOnClickListener(new View.OnClickListener() { @Override public void onClick(View v) { menu(abre); } });
        return b;
    }

    private Switch chave(final SharedPreferences p, final String nome, String rotulo) {
        Switch s = new Switch(this);
        s.setText(rotulo);
        s.setTextColor(TEXTO);
        s.setTextSize(16);
        s.setSwitchPadding(dp(16));
        s.setPadding(0, dp(14), 0, dp(14));
        s.setChecked(p.getBoolean(nome, true));
        s.setOnCheckedChangeListener(new CompoundButton.OnCheckedChangeListener() {
            @Override public void onCheckedChanged(CompoundButton c, boolean v) { p.edit().putBoolean(nome, v).apply(); }
        });
        return s;
    }

    private Button botao(String s, boolean forte) {
        Button b = new Button(this);
        b.setText(s);
        b.setAllCaps(false);
        b.setTextSize(15);
        if (forte) { b.setTextColor(FUNDO); b.setBackgroundTintList(ColorStateList.valueOf(AMBAR)); }
        return b;
    }

    private void menu(final boolean abre) {
        menuAberto = abre;
        final int l = gaveta.getLayoutParams().width;
        if (abre) {
            gaveta.setTranslationX(-l);
            gaveta.setVisibility(View.VISIBLE);
            sombra.setAlpha(0);
            sombra.setVisibility(View.VISIBLE);
        }
        sombra.animate().alpha(abre ? 1 : 0).setDuration(180);
        gaveta.animate().translationX(abre ? 0 : -l).setDuration(180).withEndAction(new Runnable() {
            @Override public void run() { if (!menuAberto) { gaveta.setVisibility(View.GONE); sombra.setVisibility(View.GONE); } }
        });
    }

    @SuppressWarnings("deprecation")
    @Override public void onBackPressed() {
        if (menuAberto) menu(false);
        else if (TelaActivity.conectado()) abrir(TelaActivity.pcHost);
        else super.onBackPressed();
    }

    @Override protected void onNewIntent(Intent i) { super.onNewIntent(i); setIntent(i); intencao(i); }

    /** O servidor abre o aplicativo pelo cabo com esta opção. */
    private void intencao(Intent i) {
        if (i != null && i.getBooleanExtra("cabo", false)) {
            i.removeExtra("cabo");
            if (getSharedPreferences("cfg", MODE_PRIVATE).getBoolean("cabo", true)) abrir("127.0.0.1");
        }
    }

    @Override protected void onStart() {
        super.onStart();
        TelaActivity.abriu();
        pcs.clear();
        cabo = false;
        relogio.post(confere);
        busca = new Busca(this);
        busca.start();
    }

    @Override protected void onStop() {
        super.onStop();
        if (busca != null) busca.parar();
        relogio.removeCallbacks(confere);
        TelaActivity.fechou();
    }

    @Override public void achou(final String nome, final String ip) {
        runOnUiThread(new Runnable() {
            @Override public void run() {
                boolean novo = !pcs.containsKey(ip);
                pcs.put(ip, new String[]{nome, String.valueOf(System.currentTimeMillis())});
                if (novo) desenhar();
            }
        });
    }

    @Override public void cabo(final boolean d) {
        runOnUiThread(new Runnable() {
            @Override public void run() {
                boolean mudou = cabo != d;
                cabo = d;
                java.util.Iterator<String[]> it = pcs.values().iterator();
                while (it.hasNext())
                    if (System.currentTimeMillis() - Long.parseLong(it.next()[1]) > 9000) { it.remove(); mudou = true; }
                if (mudou) desenhar();
            }
        });
    }

    private void desenhar() {
        // Só refaz a lista quando algo muda, para não perder o toque nem o foco.
        String pc = TelaActivity.pcNome;
        StringBuilder e = new StringBuilder().append(pc).append(TelaActivity.pcHost).append(TelaActivity.resW).append('x').append(TelaActivity.resH).append(cabo);
        for (Map.Entry<String, String[]> x : pcs.entrySet()) e.append(x.getKey()).append(x.getValue()[0]);
        if (e.toString().equals(mostrado)) return;
        mostrado = e.toString();

        ligado.removeAllViews();
        if (pc != null) {
            LinearLayout c = coluna();
            c.setPadding(dp(18), dp(16), dp(18), dp(12));
            GradientDrawable g = new GradientDrawable();
            g.setColor(CARTAO);
            g.setCornerRadius(dp(12));
            g.setStroke(dp(2), AMBAR);
            c.setBackground(g);
            c.addView(texto("Conectado a " + pc, 19, TEXTO, true));
            String via = "127.0.0.1".equals(TelaActivity.pcHost) ? "Cabo USB" : "Wi-Fi, " + TelaActivity.pcHost;
            if (TelaActivity.resW > 0) via += "\nMonitor de " + TelaActivity.resW + " × " + TelaActivity.resH;
            c.addView(texto(via, 15, FRACO, false));
            LinearLayout l = new LinearLayout(this);
            l.setPadding(0, dp(10), 0, 0);
            Button v = botao("Ver a tela", true);
            v.setOnClickListener(new View.OnClickListener() { @Override public void onClick(View x) { abrir(TelaActivity.pcHost); } });
            l.addView(v);
            Button d = botao("Desconectar", false);
            d.setOnClickListener(new View.OnClickListener() {
                @Override public void onClick(View x) { TelaActivity.desconectar(); desenhar(); }
            });
            l.addView(d);
            c.addView(l);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-1, -2);
            lp.bottomMargin = dp(20);
            ligado.addView(c, lp);
        }
        listaCabo.removeAllViews();
        if (cabo) item(listaCabo, "Computador no cabo USB", "Toque para usar este aparelho como monitor", "127.0.0.1");
        else dica(listaCabo, "Ligue o cabo e ative a Depuração USB. O Tela Extra precisa estar aberto no computador.");
        listaWifi.removeAllViews();
        for (Map.Entry<String, String[]> x : pcs.entrySet()) item(listaWifi, x.getValue()[0], x.getKey(), x.getKey());
        if (pcs.isEmpty()) dica(listaWifi, "Procurando computadores nesta rede…");
    }

    private void dica(LinearLayout l, String s) {
        TextView t = texto(s, 15, FRACO, false);
        t.setPadding(0, dp(6), 0, 0);
        l.addView(t);
    }

    private void item(LinearLayout lista, String nome, String sub, final String ip) {
        LinearLayout c = new LinearLayout(this);
        c.setOrientation(LinearLayout.VERTICAL);
        c.setPadding(dp(18), dp(16), dp(18), dp(16));
        GradientDrawable g = new GradientDrawable();
        g.setColor(CARTAO);
        g.setCornerRadius(dp(12));
        c.setBackground(new RippleDrawable(ColorStateList.valueOf(0x40FFB224), g, null));
        c.addView(texto(nome, 18, TEXTO, true));
        c.addView(texto(sub, 15, FRACO, false));
        c.setClickable(true);
        c.setFocusable(true);
        c.setOnClickListener(new View.OnClickListener() {
            @Override public void onClick(View v) { abrir(ip); }
        });
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-1, -2);
        lp.topMargin = dp(10);
        lista.addView(c, lp);
    }

    private void abrir(String host) {
        startActivity(new Intent(this, TelaActivity.class).putExtra("host", host).addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT));
    }

    private TextView texto(String s, int sp, int cor, boolean forte) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(sp);
        t.setTextColor(cor);
        if (forte) t.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        return t;
    }

    private int dp(int v) { return Math.round(v * getResources().getDisplayMetrics().density); }
}
