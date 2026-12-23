package br.com.brigido.telaextra;

import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.media.MediaFormat;
import android.os.Build;
import android.view.Surface;

import java.nio.ByteBuffer;

/** Decodifica H.264 por hardware direto na superfície da tela. */
final class Video {
    private MediaCodec codec;
    private Thread saida;
    private volatile boolean rodando;
    private volatile boolean falhou;
    private volatile boolean exibiu;
    private int entregues;
    private long inicio;
    private Runnable aoExibir;

    /** Já mostrou ao menos uma imagem desde que foi iniciado. */
    boolean exibiu() { return exibiu; }

    boolean pronto() { return codec != null && !falhou; }

    void iniciar(Surface sup, int w, int h, int fps, byte[] quadroChave, Runnable primeira) throws Exception {
        parar();
        MediaFormat f = MediaFormat.createVideoFormat("video/avc", w, h);
        byte[][] sp = parametros(quadroChave);
        if (sp[0] != null && sp[1] != null) {
            f.setByteBuffer("csd-0", ByteBuffer.wrap(sp[0]));
            f.setByteBuffer("csd-1", ByteBuffer.wrap(sp[1]));
        }
        f.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, Math.max(1 << 20, w * h));
        f.setInteger("priority", 0);
        f.setInteger("color-standard", 1);  // BT.709
        f.setInteger("color-range", 2);     // limitado
        f.setInteger("color-transfer", 3);  // SDR
        if (Build.VERSION.SDK_INT >= 30) f.setInteger("low-latency", 1);
        MediaCodec c = MediaCodec.createDecoderByType("video/avc");
        try {
            c.configure(f, sup, null, 0);
            c.start();
        } catch (Exception e) {
            c.release();
            throw e;
        }
        codec = c;
        falhou = false;
        exibiu = false;
        entregues = 0;
        inicio = System.currentTimeMillis();
        aoExibir = primeira;
        rodando = true;
        final MediaCodec cc = c;
        saida = new Thread("exibe") {
            @Override public void run() {
                android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_DISPLAY);
                MediaCodec.BufferInfo bi = new MediaCodec.BufferInfo();
                try {
                    while (rodando) {
                        int i = cc.dequeueOutputBuffer(bi, 20000);
                        if (i < 0) continue;
                        // Se já existe um quadro mais novo pronto, descarta este: menos atraso.
                        int prox = cc.dequeueOutputBuffer(bi, 0);
                        while (prox >= 0) {
                            cc.releaseOutputBuffer(i, false);
                            i = prox;
                            prox = cc.dequeueOutputBuffer(bi, 0);
                        }
                        cc.releaseOutputBuffer(i, true);
                        if (!exibiu) { exibiu = true; aoExibir.run(); }
                    }
                } catch (Exception e) {
                    if (rodando) falhou = true;
                }
            }
        };
        saida.start();
    }

    void alimentar(byte[] d, int ini, int tam, long us) throws Exception {
        if (!exibiu && entregues >= 8 && System.currentTimeMillis() - inicio > 4000)
            throw new IllegalStateException("o decodificador recebeu " + entregues + " quadros e não mostrou nenhum");
        long limite = System.currentTimeMillis() + 2000;
        while (true) {
            if (falhou) throw new IllegalStateException("decodificador parou");
            int i = codec.dequeueInputBuffer(10000);
            if (i >= 0) {
                ByteBuffer b = codec.getInputBuffer(i);
                b.clear();
                if (b.remaining() < tam) throw new IllegalStateException("quadro grande demais");
                b.put(d, ini, tam);
                codec.queueInputBuffer(i, 0, tam, us, 0);
                entregues++;
                return;
            }
            if (System.currentTimeMillis() > limite) throw new IllegalStateException("decodificador travado");
        }
    }

    void parar() {
        rodando = false;
        if (saida != null) {
            try { saida.join(500); } catch (InterruptedException e) { Thread.currentThread().interrupt(); }
            saida = null;
        }
        if (codec != null) {
            try { codec.stop(); } catch (Exception e) { /* já parado */ }
            try { codec.release(); } catch (Exception e) { /* já liberado */ }
            codec = null;
        }
    }

    /** Extrai SPS e PPS (com código de início) de um fluxo Annex-B. */
    static byte[][] parametros(byte[] d) {
        byte[][] r = new byte[2][];
        int ini = -1;
        int n = d.length;
        for (int i = 0; i + 3 <= n; i++) {
            boolean cod = d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1;
            if (!cod) continue;
            if (ini >= 0) guarda(r, d, ini, i > 0 && d[i - 1] == 0 ? i - 1 : i);
            ini = i + 3;
            if (r[0] != null && r[1] != null) return r;
            i += 2;
        }
        if (ini >= 0) guarda(r, d, ini, n);
        return r;
    }

    private static void guarda(byte[][] r, byte[] d, int ini, int fim) {
        if (ini >= fim) return;
        int t = d[ini] & 31;
        int k = t == 7 ? 0 : t == 8 ? 1 : -1;
        if (k < 0 || r[k] != null) return;
        byte[] x = new byte[4 + fim - ini];
        x[3] = 1;
        System.arraycopy(d, ini, x, 4, fim - ini);
        r[k] = x;
    }

    /** {maior lado, maior área, maior altura deitado} que o decodificador do aparelho aceita. */
    static int[] limites(int w, int h) {
        int lado = 1920, area = 1920 * 1088, curto = 1088;
        try {
            int[][] cand = {{w, h}, {3840, 2160}, {3440, 1440}, {2560, 1600}, {2560, 1440}, {1920, 1200}, {1920, 1088}, {1280, 800}, {1280, 720}};
            int ml = 0, ma = 0, mc = 0;
            for (MediaCodecInfo ci : new MediaCodecList(MediaCodecList.REGULAR_CODECS).getCodecInfos()) {
                if (ci.isEncoder() || ci.getName().startsWith("OMX.google") || ci.getName().startsWith("c2.android")) continue;
                for (String t : ci.getSupportedTypes()) {
                    if (!t.equalsIgnoreCase("video/avc")) continue;
                    MediaCodecInfo.VideoCapabilities v = ci.getCapabilitiesForType(t).getVideoCapabilities();
                    ml = Math.max(ml, Math.max(v.getSupportedWidths().getUpper(), v.getSupportedHeights().getUpper()));
                    for (int[] c : cand)
                        if (v.isSizeSupported(c[0] & ~1, c[1] & ~1)) { ma = Math.max(ma, c[0] * c[1]); mc = Math.max(mc, Math.min(c[0], c[1])); }
                    try { mc = Math.max(mc, v.getSupportedHeightsFor(1600).getUpper()); } catch (Exception e) { /* largura não aceita */ }
                }
            }
            if (ml > 0 && ma > 0) { lado = ml; area = ma; curto = Math.max(480, Math.min(mc, ml)); }
        } catch (Exception e) { /* fica com 1080p */ }
        return new int[]{lado, area, curto};
    }
}
