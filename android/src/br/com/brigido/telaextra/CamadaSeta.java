package br.com.brigido.telaextra;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Region;
import android.view.View;

/**
 * Camada fixa, do tamanho da tela, que desenha a seta do mouse por cima do vídeo.
 *
 * O vídeo (SurfaceView) fica atrás da janela. O Android informa ao compositor quais áreas da janela sobre o vídeo
 * estão vazias e não as mostra; essa conta só é refeita em um novo layout. Uma view pequena movida com setX/setY
 * entra em área "vazia" e some. Por isso a camada não se move e declara que ocupa a área toda.
 */
final class CamadaSeta extends View {
    private final Paint tinta = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final RectF onde = new RectF();
    private final int[] canto = new int[2];
    private Bitmap forma;
    private boolean visivel;
    private Runnable aoDesenhar;

    CamadaSeta(Context c, Runnable primeira) {
        super(c);
        aoDesenhar = primeira;
        setWillNotDraw(false);
    }

    void forma(Bitmap b) { forma = b; invalidate(); }

    void mostrar(float x, float y, float w, float h) {
        onde.set(x, y, x + w, y + h);
        visivel = true;
        invalidate();
    }

    void esconder() {
        if (visivel) { visivel = false; invalidate(); }
    }

    @Override protected void onDraw(Canvas c) {
        if (!visivel || forma == null) return;
        c.drawBitmap(forma, null, onde, tinta);
        if (aoDesenhar != null) { aoDesenhar.run(); aoDesenhar = null; }
    }

    /** Nada sob esta camada pode ser tratado como vazio pelo compositor. */
    @Override public boolean gatherTransparentRegion(Region r) {
        if (r != null && getWidth() > 0) {
            getLocationInWindow(canto);
            r.op(canto[0], canto[1], canto[0] + getWidth(), canto[1] + getHeight(), Region.Op.DIFFERENCE);
        }
        return false;
    }
}
