package br.com.brigido.telaextra;

/** Constantes do protocolo. Quadro = tipo (1 byte) + tamanho (4 bytes, big-endian) + dados. */
final class Prot {
    static final int VERSAO = 1;
    static final int PORTA = 48620;
    static final String PROCURA = "TELAEXTRA?1";
    static final String RESPOSTA = "TELAEXTRA!1|";

    // aparelho -> computador
    static final int C_OLA = 1, C_TOQUE = 2, C_CHAVE = 4, C_ACK = 5, C_TCHAU = 6, C_LIMITE = 7, C_VIVO = 8, C_AVISO = 9;
    // computador -> aparelho
    static final int S_ESTADO = 1, S_CONFIG = 2, S_VIDEO = 3, S_CURSOR_FORMA = 4, S_CURSOR_POS = 5, S_TCHAU = 7, S_VIVO = 8;

    private Prot() {}
}
