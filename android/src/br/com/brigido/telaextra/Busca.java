package br.com.brigido.telaextra;

import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.util.Collections;

/** Procura computadores na rede (UDP) e verifica se há um pelo cabo (adb reverse em 127.0.0.1). */
final class Busca extends Thread {
    interface Ouvinte {
        void achou(String nome, String ip);
        void cabo(boolean disponivel);
    }

    private final Ouvinte ouvinte;
    private volatile boolean ativo = true;

    Busca(Ouvinte o) { super("busca"); ouvinte = o; }

    void parar() { ativo = false; interrupt(); }

    @Override public void run() {
        while (ativo) {
            ouvinte.cabo(testaCabo());
            DatagramSocket s = null;
            try {
                s = new DatagramSocket();
                s.setBroadcast(true);
                s.setSoTimeout(400);
                byte[] p = Prot.PROCURA.getBytes("UTF-8");
                envia(s, p, InetAddress.getByName("255.255.255.255"));
                for (NetworkInterface ni : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                    if (!ni.isUp() || ni.isLoopback()) continue;
                    for (InterfaceAddress ia : ni.getInterfaceAddresses())
                        if (ia.getBroadcast() != null) envia(s, p, ia.getBroadcast());
                }
                long fim = System.currentTimeMillis() + 2000;
                byte[] buf = new byte[512];
                while (ativo && System.currentTimeMillis() < fim) {
                    try {
                        DatagramPacket r = new DatagramPacket(buf, buf.length);
                        s.receive(r);
                        String t = new String(buf, 0, r.getLength(), "UTF-8");
                        if (t.startsWith(Prot.RESPOSTA))
                            ouvinte.achou(t.substring(Prot.RESPOSTA.length()), r.getAddress().getHostAddress());
                    } catch (SocketTimeoutException e) { /* continua esperando */ }
                }
            } catch (Exception e) {
                try { Thread.sleep(1500); } catch (InterruptedException i) { return; }
            } finally {
                if (s != null) s.close();
            }
        }
    }

    private static void envia(DatagramSocket s, byte[] p, InetAddress a) {
        try { s.send(new DatagramPacket(p, p.length, a, Prot.PORTA)); } catch (Exception e) { /* rede sem broadcast */ }
    }

    private static boolean testaCabo() {
        Socket s = new Socket();
        try {
            s.connect(new InetSocketAddress("127.0.0.1", Prot.PORTA), 300);
            return true;
        } catch (Exception e) {
            return false;
        } finally {
            try { s.close(); } catch (Exception e) { /* nada */ }
        }
    }
}
