# Motor de Traducción y Empaquetado HTML (`_motor/`)

Esta carpeta contiene los scripts Python (`scripts/`) y la plantilla maestra (`plantilla/academico.css` y `plantilla/app.js`) compartidos por todos los proyectos procesados en `libros/`.

## Uso manual de los scripts

Activá el entorno virtual con las dependencias de `requirements.txt` (`PyMuPDF`, `Pillow`, `numpy`) y ejecutá desde la raíz del repositorio:

```bash
python _motor/scripts/nuevo_libro.py autor-tema-anio \
  --titulo "Título en Español" \
  --titulo-archivo "Título Real del Libro" \
  --subtitulo "Autores · Editorial · Edición"

python _motor/scripts/extraer_libro.py --libro autor-tema-anio
python _motor/scripts/dividir_fuente.py --libro autor-tema-anio
python _motor/scripts/unir_partes.py --libro autor-tema-anio <caps_divididos>
python _motor/scripts/envolver_capitulo.py --libro autor-tema-anio all
python _motor/scripts/validar_html.py --libro autor-tema-anio
python _motor/scripts/ensamblar_indice.py --libro autor-tema-anio
python _motor/scripts/empaquetar_unico.py --webp --quality 90 --hybrid \
  --src "libros/autor-tema-anio/salida_html/index.html" \
  --out "biblioteca/Título Real del Libro.html"
```

*(Opcionalmente, podés definir `export PDF_PYTHON=/ruta/a/tu/python` para que `unir_partes.py` invoque un intérprete específico).*
