package br.com.brigido.telaextra;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.DialogInterface;
import android.content.SharedPreferences;
import android.content.pm.ActivityInfo;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Point;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.TextView;

import org.json.JSONObject;

import java.nio.ByteBuffer;

/** Tela cheia: mostra o monitor, o ponteiro do mouse e devolve o toque. */
public class TelaActivity extends Activity implements SurfaceHolder.Callback {
    private FrameLayout raiz;
    private SurfaceView video;
    private CamadaSeta cursor;
    private TextView aviso;
    private final Handler ui = new Handler(Looper.getMainLooper());

    private String host;
    private boolean toque;
    private volatile Conexao con;
    private volatile Surface2 sup;          // superfície atual
    private volatile boolean visivel, encerrado;
    private Thread rede;
    private WifiManager.WifiLock wifi;

    // tamanho da área de trabalho no Windows (o vídeo pode vir reduzido)
    private int mesaW = 16, mesaH = 9;
    private int curX, curY, curW, curH;
    private boolean curVisivel;
    private int limLado, limArea, limCurto;
    private volatile boolean jaExibiu;

    // ---- o que a tela principal mostra
    static volatile String pcNome, pcHost;
    static volatile int resW, resH;
    private static TelaActivity atual;
    private static int abertas;            // telas do aplicativo visíveis
    private volatile boolean manter;       // no menu: a conexão continua

    static boolean conectado() { return pcNome != null; }

    static void desconectar() {
        TelaActivity t = atual;
        if (t == null) return;
        t.encerrado = true;
        Conexao c = t.con;
        if (c != null) c.despedir();
        pcNome = null;
        t.finish();
    }

    static void abriu() { abertas++; }

    /** Chamado quando uma tela some. Se nenhuma outra aparecer logo, a pessoa saiu do aplicativo. */
    static void fechou() {
        abertas--;
        new Handler(Looper.getMainLooper()).postDelayed(new Runnable() {
            @Override public void run() {
                TelaActivity t = atual;
                if (abertas <= 0 && t != null) t.pausar();
            }
        }, 900);
    }

    /** Troca de superfície é detectada pela identidade deste objeto. */
    private static final class Surface2 {
        final android.view.Surface s;
        Surface2(android.view.Surface s) { this.s = s; }
    }

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        host = getIntent().getStringExtra("host");
        atual = this;
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            lp.layoutInDisplayCutoutMode = Build.VERSION.SDK_INT >= 30
                    ? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                    : WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(lp);
        }

        raiz = new FrameLayout(this);
        raiz.setBackgroundColor(Color.BLACK);
        raiz.setClipChildren(true);
        video = new SurfaceView(this);
        video.getHolder().addCallback(this);
        raiz.addView(video, new FrameLayout.LayoutParams(-1, -1, Gravity.CENTER));
        cursor = new CamadaSeta(this, new Runnable() {
            @Override public void run() {
                Conexao c = con;
                try { if (c != null) c.enviar(Prot.C_AVISO, "seta desenhada na tela".getBytes("UTF-8")); } catch (Exception e) { /* só diagnóstico */ }
            }
        });
        raiz.addView(cursor, new FrameLayout.LayoutParams(-1, -1));
        aviso = new TextView(this);
        aviso.setTextColor(0xFFE9EDF1);
        aviso.setTextSize(20);
        aviso.setGravity(Gravity.CENTER);
        int m = (int) (32 * getResources().getDisplayMetrics().density);
        aviso.setPadding(m, m, m, m);
        aviso.setBackgroundColor(0xF214181D);
        raiz.addView(aviso, new FrameLayout.LayoutParams(-1, -1));
        setContentView(raiz);

        raiz.addOnLayoutChangeListener(new View.OnLayoutChangeListener() {
            @Override public void onLayoutChange(View v, int l, int t, int r, int bt, int ol, int ot, int or, int ob) {
                if (r - l != or - ol || bt - t != ob - ot) ui.post(new Runnable() {
                    @Override public void run() { ajustar(); }
                });
            }
        });
        raiz.setOnTouchListener(new View.OnTouchListener() {
            @Override public boolean onTouch(View v, MotionEvent e) { return tocar(e); }
        });
        setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE);
        avisar("Conectando ao computador…");
    }

    @Override protected void onNewIntent(android.content.Intent i) {
        super.onNewIntent(i);
        String h = i.getStringExtra("host");
        if (h != null && !h.equals(host)) {
            host = h;
            jaExibiu = false;
            avisar("Conectando ao computador…");
            Conexao c = con;
            if (c != null) c.despedir();
        }
    }

    @SuppressWarnings("deprecation")
    private void imersivo() {
        getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    }

    @Override public void onWindowFocusChanged(boolean f) {
        super.onWindowFocusChanged(f);
        if (f) imersivo();
    }

    @SuppressWarnings("deprecation")
    @Override protected void onStart() {
        super.onStart();
        abriu();
        SharedPreferences p = getSharedPreferences("cfg", MODE_PRIVATE);
        toque = p.getBoolean("toque", true);
        if (p.getBoolean("acesa", true)) getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        manter = false;
        if (visivel && rede != null && rede.isAlive()) return; // voltou do menu
        visivel = true;
        if (!"127.0.0.1".equals(host)) {
            try {
                WifiManager wm = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
                wifi = wm.createWifiLock(Build.VERSION.SDK_INT >= 29 ? 4 /* baixa latência */ : WifiManager.WIFI_MODE_FULL_HIGH_PERF, "telaextra");
                wifi.acquire();
            } catch (Exception e) { wifi = null; }
        }
        final Thread anterior = rede;
        rede = new Thread("rede") {
            @Override public void run() {
                if (anterior != null) try { anterior.join(5000); } catch (InterruptedException e) { return; }
                sessoes(this);
            }
        };
        rede.start();
    }

    @Override protected void onStop() {
        super.onStop();
        fechou();
        if (!manter || isFinishing()) pausar();
    }

    @Override protected void onDestroy() {
        super.onDestroy();
        pausar();
        if (atual == this) { atual = null; pcNome = null; }
    }

    private void pausar() {
        visivel = false;
        if (atual == this) pcNome = null;
        Conexao c = con;
        // Sem "tchau": o computador guarda o monitor por alguns segundos, caso a pessoa volte logo.
        if (c != null) c.fechar();
        if (rede != null) rede.interrupt();
        if (wifi != null) { try { wifi.release(); } catch (Exception e) { /* nada */ } wifi = null; }
    }

    // ---------------------------------------------------------------- rede

    private void sessoes(Thread eu) {
        long desde = System.currentTimeMillis();
        while (visivel && !encerrado && rede == eu) {
            final Video dec = new Video();
            String erro;
            try {
                Conexao c = new Conexao();
                con = c;
                Ouvinte o = new Ouvinte(c, dec);
                c.conectar(host, segredo(), o, ola());
                o.desde = desde;
                c.ler(o);
                erro = "A conexão foi encerrada.";
            } catch (Fim f) {
                encerrar(f.getMessage());
                erro = null;
            } catch (Exception e) {
                erro = e.getMessage() == null ? e.toString() : e.getMessage();
            }
            Conexao c = con;
            if (c != null) c.fechar();
            dec.parar();
            if (rede == eu) pcNome = null;
            if (erro == null || encerrado || !visivel) return;
            if (jaExibiu) { desde = System.currentTimeMillis(); jaExibiu = false; }
            if (System.currentTimeMillis() - desde > 45000) {
                encerrar("Não consegui conectar ao computador.\n\nConfira se o Tela Extra está aberto no Windows e se o aparelho está no cabo ou na mesma rede Wi-Fi.");
                return;
            }
            avisar("Reconectando…\n\n" + erro);
            try { Thread.sleep(1200); } catch (InterruptedException e) { return; }
        }
    }

    private static final class Fim extends Exception {
        Fim(String m) { super(m); }
    }

    private String segredo() {
        SharedPreferences p = getSharedPreferences("cfg", MODE_PRIVATE);
        String s = p.getString("segredo", null);
        if (s == null) {
            byte[] r = new byte[32];
            new java.security.SecureRandom().nextBytes(r);
            s = Conexao.hex(r);
            p.edit().putString("segredo", s).commit();
        }
        return s;
    }

    @SuppressWarnings("deprecation")
    private JSONObject ola() throws Exception {
        Point t = new Point();
        android.view.Display d = getWindowManager().getDefaultDisplay();
        d.getRealSize(t);
        int w = Math.max(t.x, t.y) & ~1, h = Math.min(t.x, t.y) & ~1;
        if (limArea == 0) { int[] l = Video.limites(w, h); limLado = l[0]; limArea = l[1]; limCurto = l[2]; }
        JSONObject j = new JSONObject();
        j.put("versao", Prot.VERSAO);
        String marca = Build.MANUFACTURER == null ? "" : Build.MANUFACTURER;
        String nome = null;
        try { nome = android.provider.Settings.Global.getString(getContentResolver(), "device_name"); } catch (Exception e) { /* usa o modelo */ }
        j.put("nome", nome != null && nome.length() > 0 ? nome : marca + " " + Build.MODEL);
        j.put("modelo", Build.MODEL);
        j.put("largura", w);
        j.put("altura", h);
        j.put("hz", Math.round(d.getRefreshRate()));
        j.put("maxLado", limLado);
        j.put("maxArea", limArea);
        j.put("maxCurto", limCurto);
        j.put("cabo", "127.0.0.1".equals(host));
        return j;
    }

    private final class Ouvinte implements Conexao.Ouvinte {
        final Conexao c;
        final Video dec;
        long desde;
        String codigo = "";
        int vw, vh, fps = 60;
        Surface2 usada;
        boolean pediuChave;

        Ouvinte(Conexao c, Video dec) { this.c = c; this.dec = dec; }

        @Override public void codigo(String s) { codigo = s; }

        @Override public void quadro(int tipo, byte[] d) throws Exception {
            switch (tipo) {
                case Prot.S_ESTADO: {
                    JSONObject j = new JSONObject(new String(d, "UTF-8"));
                    String e = j.optString("estado"), m = j.optString("msg");
                    if (e.equals("aprovar")) avisar("Autorize este aparelho no computador\n\nCódigo: " + codigo);
                    else if (e.equals("pc")) { pcHost = host; pcNome = m; avisar("Conectado. Preparando o monitor…"); }
                    else if (e.equals("preparando")) avisar("Criando o monitor no Windows…");
                    else if (e.equals("fim")) throw new Fim(m);
                    break;
                }
                case Prot.S_CONFIG: {
                    ByteBuffer b = ByteBuffer.wrap(d);
                    vw = b.getInt(); vh = b.getInt();
                    final int mw = b.getInt(), mh = b.getInt();
                    fps = b.getInt();
                    dec.parar();
                    usada = null;
                    resW = mw; resH = mh;
                    if (!jaExibiu) avisar("Monitor criado. Aguardando a imagem…");
                    ui.post(new Runnable() {
                        @Override public void run() {
                            mesaW = mw; mesaH = mh;
                            setRequestedOrientation(mh > mw ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
                                    : ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE);
                            ajustar();
                        }
                    });
                    break;
                }
                case Prot.S_VIDEO: video(d); break;
                case Prot.S_CURSOR_FORMA: {
                    ByteBuffer b = ByteBuffer.wrap(d);
                    final int w = b.getInt(), h = b.getInt();
                    if (w <= 0 || h <= 0 || w > 512 || h > 512 || d.length < 8 + w * h * 4) break;
                    int[] px = new int[w * h];
                    for (int i = 0; i < px.length; i++) {
                        int r = b.get() & 255, g = b.get() & 255, bl = b.get() & 255, a = b.get() & 255;
                        px[i] = a << 24 | r << 16 | g << 8 | bl;
                    }
                    final Bitmap bm = Bitmap.createBitmap(px, w, h, Bitmap.Config.ARGB_8888);
                    ui.post(new Runnable() {
                        @Override public void run() { curW = w; curH = h; cursor.forma(bm); posCursor(); }
                    });
                    break;
                }
                case Prot.S_CURSOR_POS: {
                    ByteBuffer b = ByteBuffer.wrap(d);
                    final boolean vis = b.get() != 0;
                    final int x = b.getInt(), y = b.getInt();
                    ui.post(new Runnable() {
                        @Override public void run() { curVisivel = vis; curX = x; curY = y; posCursor(); }
                    });
                    break;
                }
                case Prot.S_TCHAU: throw new Fim(new String(d, "UTF-8"));
                default: break;
            }
        }

        private void video(byte[] d) throws Exception {
            int id = ((d[0] & 255) << 24) | ((d[1] & 255) << 16) | ((d[2] & 255) << 8) | (d[3] & 255);
            boolean chave = d[4] != 0;
            Surface2 s = sup;
            try {
                if (s == null) {
                    if (dec.pronto()) dec.parar();
                    usada = null;
                } else {
                    if (usada != s || !dec.pronto()) {
                        if (chave) {
                            byte[] so = java.util.Arrays.copyOfRange(d, 5, d.length);
                            dec.iniciar(s.s, vw, vh, fps, so, new Runnable() {
                                @Override public void run() { jaExibiu = true; avisar(null); }
                            });
                            usada = s;
                            pediuChave = false;
                        } else if (!pediuChave) {
                            pediuChave = true;
                            c.enviar(Prot.C_CHAVE, new byte[0]);
                        }
                    }
                    if (usada == s) dec.alimentar(d, 5, d.length - 5, System.nanoTime() / 1000);
                }
            } catch (Exception e) {
                boolean mostrava = dec.exibiu() && usada == s;
                dec.parar();
                usada = null;
                pediuChave = false;
                String m = "vídeo " + vw + "x" + vh + ": " + e;
                c.enviar(Prot.C_AVISO, m.getBytes("UTF-8"));
                if (s != null && s == sup && !mostrava) {
                    // O decodificador recusou este tamanho: pede o vídeo menor. A resolução no Windows não muda.
                    limArea = (int) Math.min((long) vw * vh * 6 / 10, limArea);
                    if (limArea < 300000) throw new Fim("O decodificador de vídeo deste aparelho não aceitou a imagem.");
                    c.enviarInt(Prot.C_LIMITE, limArea);
                } else {
                    c.enviar(Prot.C_CHAVE, new byte[0]);
                }
            }
            c.enviarInt(Prot.C_ACK, id);
        }
    }

    // ---------------------------------------------------------------- interface

    private void avisar(final String m) {
        ui.post(new Runnable() {
            @Override public void run() {
                aviso.setVisibility(m == null ? View.GONE : View.VISIBLE);
                if (m != null) aviso.setText(m);
            }
        });
    }

    private void encerrar(final String m) {
        if (encerrado) return;
        encerrado = true;
        ui.post(new Runnable() {
            @Override public void run() {
                if (isFinishing()) return;
                if (m == null || m.length() == 0) { finish(); return; }
                if (manter) { // a pessoa está na tela principal
                    android.widget.Toast.makeText(getApplicationContext(), m, android.widget.Toast.LENGTH_LONG).show();
                    finish();
                    return;
                }
                new AlertDialog.Builder(TelaActivity.this).setMessage(m).setCancelable(false)
                        .setPositiveButton("Voltar", new DialogInterface.OnClickListener() {
                            @Override public void onClick(DialogInterface di, int w) { finish(); }
                        }).show();
            }
        });
    }

    private void ajustar() {
        int W = raiz.getWidth(), H = raiz.getHeight();
        if (W == 0 || H == 0) return;
        int w = W, h = (int) Math.round((double) W * mesaH / mesaW);
        if (h > H) { h = H; w = (int) Math.round((double) H * mesaW / mesaH); }
        // Diferença de 1 ou 2 pixels é arredondamento: preenche a tela para manter 1:1.
        if (Math.abs(W - w) <= 2) w = W;
        if (Math.abs(H - h) <= 2) h = H;
        FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) video.getLayoutParams();
        if (lp.width != w || lp.height != h) {
            lp.width = w; lp.height = h; lp.gravity = Gravity.CENTER;
            video.setLayoutParams(lp);
        }
        ui.post(new Runnable() { @Override public void run() { posCursor(); } });
    }

    private void posCursor() {
        if (!curVisivel || curW == 0 || video.getWidth() == 0) { cursor.esconder(); return; }
        float ex = (float) video.getWidth() / mesaW, ey = (float) video.getHeight() / mesaH;
        cursor.mostrar(video.getLeft() + curX * ex, video.getTop() + curY * ey, curW * ex, curH * ey);
    }

    /** Formato: n, depois n x (id, ação, x u16, y u16). Ação: 0 desce, 1 move, 2 sobe, 3 cancela. */
    private boolean tocar(MotionEvent e) {
        Conexao c = con;
        if (!toque || c == null || video.getWidth() == 0) return true;
        int a = e.getActionMasked(), n = Math.min(e.getPointerCount(), 10), idx = e.getActionIndex();
        ByteBuffer b = ByteBuffer.allocate(1 + n * 6);
        b.put((byte) n);
        for (int i = 0; i < n; i++) {
            int ac = 1;
            if (a == MotionEvent.ACTION_CANCEL) ac = 3;
            else if (i == idx) {
                if (a == MotionEvent.ACTION_DOWN || a == MotionEvent.ACTION_POINTER_DOWN) ac = 0;
                else if (a == MotionEvent.ACTION_UP || a == MotionEvent.ACTION_POINTER_UP) ac = 2;
            }
            b.put((byte) e.getPointerId(i)).put((byte) ac);
            b.putShort(norma(e.getX(i) - video.getLeft(), video.getWidth()));
            b.putShort(norma(e.getY(i) - video.getTop(), video.getHeight()));
        }
        c.enviar(Prot.C_TOQUE, b.array());
        return true;
    }

    private static short norma(float v, int t) {
        return (short) Math.round(Math.max(0f, Math.min(1f, v / t)) * 65535f);
    }

    @SuppressWarnings("deprecation")
    @Override public void onBackPressed() {
        new AlertDialog.Builder(this).setTitle("Tela Extra")
                .setItems(new String[]{"Continuar usando como monitor", "Ir para a tela principal", "Desconectar"}, new DialogInterface.OnClickListener() {
                    @Override public void onClick(DialogInterface d, int w) {
                        if (w == 1) {
                            manter = true;
                            startActivity(new android.content.Intent(TelaActivity.this, MainActivity.class)
                                    .addFlags(android.content.Intent.FLAG_ACTIVITY_REORDER_TO_FRONT));
                        } else if (w == 2) desconectar();
                    }
                })
                .show();
    }

    @Override public void surfaceCreated(SurfaceHolder h) {}
    @Override public void surfaceChanged(SurfaceHolder h, int f, int w, int hh) {
        Surface2 s = sup;
        if (s == null || s.s != h.getSurface()) {
            sup = new Surface2(h.getSurface());
            Conexao c = con;
            if (c != null) c.enviar(Prot.C_CHAVE, new byte[0]);
        }
    }
    @Override public void surfaceDestroyed(SurfaceHolder h) { sup = null; }
}
