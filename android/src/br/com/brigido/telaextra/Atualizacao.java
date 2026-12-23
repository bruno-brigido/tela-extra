package br.com.brigido.telaextra;

import android.app.Activity;
import android.app.AlertDialog;
import android.app.PendingIntent;
import android.content.DialogInterface;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.security.MessageDigest;

/** Procura e instala versões novas, só quando a pessoa pede. O Android confere a assinatura do APK. */
final class Atualizacao {
    static final String BASE = "https://github.com/bruno-brigido/tela-extra/releases";

    interface Aviso { void texto(String s, boolean ocupado); }

    private final Activity tela;
    private final Aviso aviso;
    private boolean ocupado;

    Atualizacao(Activity a, Aviso v) { tela = a; aviso = v; }

    private void diz(final String s, final boolean oc) {
        tela.runOnUiThread(new Runnable() {
            @Override public void run() { ocupado = oc; aviso.texto(s, oc); }
        });
    }

    void procurar() {
        if (ocupado) return;
        diz("Procurando…", true);
        new Thread("atualizacao") {
            @Override public void run() {
                try {
                    byte[] j = baixar(BASE + "/latest/download/atualizacao.json", 1 << 20, 0);
                    if (j == null) { diz("Ainda não há nenhuma versão publicada para baixar.", false); return; }
                    final JSONObject m = new JSONObject(new String(j, "UTF-8"));
                    int minha = tela.getPackageManager().getPackageInfo(tela.getPackageName(), 0).versionCode;
                    if (m.getInt("codigo") <= minha) { diz("Você já está na versão mais nova.", false); return; }
                    if (!m.getString("versao").matches("\\d+\\.\\d+\\.\\d+")) throw new IOException("versão inválida");
                    diz("Versão " + m.getString("versao") + " disponível.", false);
                    final String novidades = texto(m.getJSONArray("mudancas"), versao(tela));
                    tela.runOnUiThread(new Runnable() {
                        @Override public void run() { oferecer(m, novidades); }
                    });
                } catch (Exception e) {
                    diz("Não consegui procurar atualização. Confira a internet e tente de novo.", false);
                }
            }
        }.start();
    }

    private void oferecer(final JSONObject m, String novidades) {
        if (tela.isFinishing()) return;
        new AlertDialog.Builder(tela).setTitle("Versão " + m.optString("versao") + " disponível").setMessage(novidades)
                .setPositiveButton("Atualizar agora", new DialogInterface.OnClickListener() {
                    @Override public void onClick(DialogInterface d, int w) { instalar(m); }
                })
                .setNegativeButton("Depois", null).show();
    }

    private void instalar(final JSONObject m) {
        if (Build.VERSION.SDK_INT >= 26 && !tela.getPackageManager().canRequestPackageInstalls()) {
            new AlertDialog.Builder(tela).setMessage("Para atualizar por aqui, permita que o Tela Extra instale aplicativos. Depois volte e toque em Procurar atualização.")
                    .setPositiveButton("Abrir configuração", new DialogInterface.OnClickListener() {
                        @Override public void onClick(DialogInterface d, int w) {
                            try {
                                tela.startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + tela.getPackageName())));
                            } catch (Exception e) { tela.startActivity(new Intent(Settings.ACTION_SECURITY_SETTINGS)); }
                        }
                    })
                    .setNegativeButton("Cancelar", null).show();
            return;
        }
        if (ocupado) return;
        diz("Baixando…", true);
        new Thread("baixa") {
            @Override public void run() {
                try {
                    JSONObject a = m.getJSONObject("android");
                    byte[] apk = baixar(BASE + "/download/v" + m.getString("versao") + "/TelaExtra.apk", 200 << 20, a.getInt("tamanho"));
                    if (apk == null) throw new IOException("o aplicativo desta versão não foi encontrado");
                    if (!Conexao.hex(MessageDigest.getInstance("SHA-256").digest(apk)).equalsIgnoreCase(a.getString("sha256")))
                        throw new IOException("o arquivo veio incompleto");
                    diz("Confirme a instalação na janela do Android.", false);
                    PackageInstaller pi = tela.getPackageManager().getPackageInstaller();
                    PackageInstaller.SessionParams sp = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
                    sp.setAppPackageName(tela.getPackageName());
                    int id = pi.createSession(sp);
                    PackageInstaller.Session s = pi.openSession(id);
                    try {
                        OutputStream o = s.openWrite("app", 0, apk.length);
                        o.write(apk);
                        s.fsync(o);
                        o.close();
                        // O sistema preenche o resultado neste Intent, por isso ele precisa ser alterável.
                        int fl = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
                        s.commit(PendingIntent.getBroadcast(tela, id, new Intent(tela, InstalaReceiver.class), fl).getIntentSender());
                    } finally { s.close(); }
                } catch (Exception e) {
                    diz("A atualização não foi instalada: " + e.getMessage(), false);
                }
            }
        }.start();
    }

    /** null = não existe (404). */
    private byte[] baixar(String url, int limite, int total) throws IOException {
        HttpURLConnection c = (HttpURLConnection) new URL(url).openConnection();
        c.setConnectTimeout(10000);
        c.setReadTimeout(30000);
        c.setUseCaches(false);
        try {
            int st = c.getResponseCode();
            if (st == 404) return null;
            if (st != 200) throw new IOException("o servidor respondeu " + st);
            InputStream i = c.getInputStream();
            ByteArrayOutputStream o = new ByteArrayOutputStream();
            byte[] b = new byte[65536];
            int n, ult = -1;
            while ((n = i.read(b)) > 0) {
                o.write(b, 0, n);
                if (o.size() > limite) throw new IOException("arquivo maior que o esperado");
                int p = total > 0 ? (int) Math.min(100, o.size() * 100L / total) : -1;
                if (p != ult) { ult = p; diz("Baixando… " + p + "%", true); }
            }
            return o.toByteArray();
        } finally { c.disconnect(); }
    }

    static String versao(Activity a) {
        try { return a.getPackageManager().getPackageInfo(a.getPackageName(), 0).versionName; } catch (Exception e) { return ""; }
    }

    static boolean maisNova(String a, String b) {
        try {
            String[] x = a.split("\\."), y = b.split("\\.");
            for (int i = 0; i < 3; i++) {
                int d = Integer.parseInt(x[i]) - Integer.parseInt(y[i]);
                if (d != 0) return d > 0;
            }
        } catch (Exception e) { /* formato desconhecido */ }
        return false;
    }

    /** Texto das alterações; com `desde`, só as versões mais novas que ela. */
    static String texto(JSONArray l, String desde) throws Exception {
        StringBuilder s = new StringBuilder();
        for (int i = 0; i < l.length(); i++) {
            JSONObject m = l.getJSONObject(i);
            if (desde != null && !maisNova(m.getString("versao"), desde)) continue;
            if (s.length() > 0) s.append("\n\n");
            s.append("Versão ").append(m.getString("versao")).append(" (").append(m.getString("data")).append(")");
            JSONArray it = m.getJSONArray("itens");
            for (int k = 0; k < it.length(); k++) {
                String t = it.getJSONObject(k).getString("tipo");
                s.append("\n\n").append(t.equals("novo") ? "Novo: " : t.equals("corrigido") ? "Corrigido: " : "Mudou: ").append(it.getJSONObject(k).getString("texto"));
            }
        }
        return s.toString();
    }

    static void historico(Activity a) {
        String t;
        try {
            InputStream i = a.getAssets().open("mudancas.json");
            ByteArrayOutputStream o = new ByteArrayOutputStream();
            byte[] b = new byte[8192];
            int n;
            while ((n = i.read(b)) > 0) o.write(b, 0, n);
            i.close();
            t = texto(new JSONArray(new String(o.toByteArray(), "UTF-8")), null);
        } catch (Exception e) { t = "Não consegui abrir o histórico."; }
        new AlertDialog.Builder(a).setTitle("Histórico de alterações").setMessage(t).setPositiveButton("Fechar", null).show();
    }
}
