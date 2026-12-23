package br.com.brigido.telaextra;

import org.json.JSONObject;

import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.security.cert.X509Certificate;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509TrustManager;

/**
 * Conexão cifrada (TLS) com o computador.
 * O computador usa um certificado próprio, então não há autoridade para validar. Em vez disso, a chave do aparelho
 * é derivada do certificado apresentado: um computador falso recebe uma chave que não serve no verdadeiro, e o código
 * exibido nas duas telas na primeira conexão fica diferente.
 */
final class Conexao {
    interface Ouvinte {
        void codigo(String codigo);
        void quadro(int tipo, byte[] dados) throws Exception;
    }

    private SSLSocket socket;
    private DataInputStream entrada;
    private OutputStream saida;
    private final LinkedBlockingQueue<byte[]> fila = new LinkedBlockingQueue<byte[]>(2000);
    private volatile boolean aberto;

    static String hex(byte[] b) {
        StringBuilder s = new StringBuilder();
        for (byte x : b) s.append(String.format("%02x", x & 0xff));
        return s.toString();
    }

    void conectar(String host, String segredo, Ouvinte o, JSONObject ola) throws Exception {
        SSLContext ctx = SSLContext.getInstance("TLS");
        ctx.init(null, new TrustManager[]{new X509TrustManager() {
            @Override public void checkClientTrusted(X509Certificate[] c, String a) {}
            @Override public void checkServerTrusted(X509Certificate[] c, String a) {}
            @Override public X509Certificate[] getAcceptedIssuers() { return new X509Certificate[0]; }
        }}, new SecureRandom());
        Socket tcp = new Socket();
        tcp.setTcpNoDelay(true);
        tcp.setReceiveBufferSize(1 << 20);
        tcp.connect(new InetSocketAddress(host, Prot.PORTA), 4000);
        tcp.setSoTimeout(8000);
        try {
            socket = (SSLSocket) ctx.getSocketFactory().createSocket(tcp, host, Prot.PORTA, true);
            socket.startHandshake();
        } catch (Exception e) {
            tcp.close();
            throw e;
        }
        byte[] cert = socket.getSession().getPeerCertificates()[0].getEncoded();
        MessageDigest sha = MessageDigest.getInstance("SHA-256");
        sha.update(segredo.getBytes("UTF-8"));
        String chave = hex(sha.digest(cert));
        o.codigo(codigoDe(chave));
        ola.put("chave", chave);

        entrada = new DataInputStream(new BufferedInputStream(socket.getInputStream(), 1 << 18));
        saida = socket.getOutputStream();
        aberto = true;
        Thread t = new Thread("envio") {
            @Override public void run() { enviaTudo(); }
        };
        t.setDaemon(true);
        t.start();
        enviar(Prot.C_OLA, ola.toString().getBytes("UTF-8"));
    }

    /** Mesmo cálculo no computador: 6 dígitos tirados do SHA-256 da chave. */
    static String codigoDe(String chave) throws Exception {
        byte[] h = MessageDigest.getInstance("SHA-256").digest(chave.getBytes("UTF-8"));
        long n = ((h[0] & 0xffL) << 24) | ((h[1] & 0xffL) << 16) | ((h[2] & 0xffL) << 8) | (h[3] & 0xffL);
        String s = String.format("%06d", n % 1000000L);
        return s.substring(0, 3) + " " + s.substring(3);
    }

    /** Lê até a conexão cair. */
    void ler(Ouvinte o) throws Exception {
        while (aberto) {
            int tipo = entrada.readUnsignedByte();
            int tam = entrada.readInt();
            if (tam < 0 || tam > (64 << 20)) throw new IOException("quadro inválido");
            byte[] d = new byte[tam];
            entrada.readFully(d);
            if (tipo == Prot.S_VIVO) continue;
            o.quadro(tipo, d);
        }
    }

    void enviar(int tipo, byte[] d) {
        byte[] q = new byte[5 + d.length];
        q[0] = (byte) tipo;
        q[1] = (byte) (d.length >> 24);
        q[2] = (byte) (d.length >> 16);
        q[3] = (byte) (d.length >> 8);
        q[4] = (byte) d.length;
        System.arraycopy(d, 0, q, 5, d.length);
        fila.offer(q);
    }

    void enviarInt(int tipo, int v) {
        enviar(tipo, new byte[]{(byte) (v >> 24), (byte) (v >> 16), (byte) (v >> 8), (byte) v});
    }

    private void enviaTudo() {
        byte[] vivo = {(byte) Prot.C_VIVO, 0, 0, 0, 0};
        try {
            while (aberto) {
                byte[] q = fila.poll(1500, TimeUnit.MILLISECONDS);
                saida.write(q == null ? vivo : q);
                saida.flush();
                if (q != null && q[0] == Prot.C_TCHAU) break;
            }
        } catch (Exception e) { /* a leitura percebe a queda */ }
        fechar();
    }

    /** Avisa o computador para remover o monitor já e fecha. */
    void despedir() { if (aberto) enviar(Prot.C_TCHAU, new byte[0]); }

    void fechar() {
        aberto = false;
        final SSLSocket s = socket;
        if (s == null) return;
        Thread t = new Thread("fecha") {
            @Override public void run() { try { s.close(); } catch (Exception e) { /* nada */ } }
        };
        t.start();
    }
}
