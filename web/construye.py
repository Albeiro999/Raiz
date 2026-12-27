#!/usr/bin/env python3
"""Monta la página de descarga, en español e inglés, a partir de `pagina.html`.

    python3 web/construye.py <carpeta de salida> [--version version.json]

`version.json` es la última versión publicada, tal como la da GitHub: `gh api repos/<repo>/releases/latest`.
En la plantilla, cada texto va en los dos idiomas: [[español||inglés]].
"""
import argparse, hashlib, json, re, shutil, sys, tomllib
from pathlib import Path

WEB = Path(__file__).resolve().parent
RAIZ = WEB.parent
REPO = tomllib.loads((RAIZ / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["repository"]
DUEÑO, NOMBRE = REPO.split("/")[-2:]
SITIO = f"https://{DUEÑO.lower()}.github.io/{NOMBRE}/"

# Las páginas del programa: imagen, icono, nombre, qué cuenta y el trozo que se ve en un teléfono (x, y, ancho).
PAGINAS = [
    ("room", "pala", "Hacer sitio", "Make room", (1060, 300, 700),
     "Di cuánto quieres tener libre y Raíz propone qué quitar: lo que se vuelve a crear solo y los programas que no abres desde hace meses. Ves cómo quedará el disco antes de tocar nada, y decides tú.",
     "Say how much space you want free and Raíz suggests what to remove: what gets created again on its own, and the programs you haven't opened for months. You see how the disk will look before anything is touched, and you decide."),
    ("disk", "discos", "Disco", "Disk", (365, 270, 740),
     "En qué se te va el disco, capa a capa, como esta página. Pulsa una piedra y se excava. Y la próxima vez te dice qué ha crecido.",
     "What fills your disk, layer by layer, like this page. Click a stone to dig into it. Next time it tells you what has grown."),
    ("home", "planta", "Inicio", "Home", (378, 20, 790),
     "Cada programa es una planta: cuanto más honda la raíz, más ocupa. Si llevas meses sin abrirlo, se le secan las hojas.",
     "Every program is a plant: the deeper the root, the more space it takes. If you haven't opened it for months, its leaves dry up."),
    ("wizard", "quitar", "Quitar un programa", "Remove a program", (30, 226, 745),
     "Primero se abre su propio desinstalador. Después Raíz busca lo que ha dejado y te lo enseña, con el porqué de cada cosa. Tú eliges qué se va.",
     "First, its own uninstaller runs. Then Raíz looks for what it left and shows it to you, with the reason for each item. You choose what goes."),
    ("programs", "programa", "Programas", "Programs", (395, 345, 690),
     "Quita uno o muchos a la vez. Raíz va de uno en uno y, si alguno se atasca, te lo saltas.",
     "Remove one or many at once. Raíz goes through them one by one, and if one gets stuck you can skip it."),
    ("cleanup", "escoba", "Limpieza", "Clean-up", (395, 235, 700),
     "Sobras de programas que ya no están, aunque no los quitaras con Raíz, juegos que Steam o Epic olvidaron en el disco y archivos temporales que ya no sirven.",
     "Leftovers of programs that are gone, even if you didn't remove them with Raíz, games that Steam or Epic forgot on the disk, and temporary files that are no longer needed."),
    ("startup", "arranque", "Arranque", "Startup", (395, 120, 700),
     "Lo que se abre con Windows, con un interruptor para cada programa. Si alguno es mejor dejarlo encendido, te lo dice.",
     "What opens with Windows, with a switch for each program. If one is better left on, it tells you."),
]


def visor():
    """Las pestañas y sus paneles. Sin JavaScript se ven todos, uno debajo de otro."""
    pestañas, paneles = [], []
    for n, (imagen, icono, es, en, (x, y, w), texto, text) in enumerate(PAGINAS):
        pestañas.append(f'        <button type="button" role="tab" id="p-{imagen}" aria-controls="v-{imagen}" aria-selected="{"true" if n == 0 else "false"}"><svg class="i"><use href="#i-{icono}"/></svg>[[{es}||{en}]]</button>')
        ruta = f"{{{{raiz}}}}img/[[es||en]]/{imagen}"
        paneles.append(f'''      <div role="tabpanel" id="v-{imagen}" aria-labelledby="p-{imagen}" style="--x:{x};--y:{y};--w:{w}">
        <h3>[[{es}||{en}]]</h3>
        <p>[[{texto}||{text}]]</p>
        <a class="foto" href="{ruta}-light.webp"><picture><source media="(prefers-color-scheme: dark)" srcset="{ruta}-dark.webp"><img src="{ruta}-light.webp" width="1800" height="1235" loading="lazy" alt="[[La página «{es}» de Raíz||The “{en}” page of Raíz]]"></picture></a>
      </div>''')
    return "\n".join(pestañas), "\n".join(paneles)


def ficha(version):
    """Para que los buscadores sepan que es un programa, para qué Windows y que es gratis."""
    d = {"@context": "https://schema.org", "@type": "SoftwareApplication", "name": "Raíz", "operatingSystem": "Windows 10, Windows 11", "applicationCategory": "UtilitiesApplication",
         "softwareVersion": version, "url": SITIO, "downloadUrl": f"{REPO}/releases/latest/download/Raiz-instalador.exe", "license": f"{REPO}/blob/main/LICENSE", "isAccessibleForFree": True, "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"}}
    return json.dumps(d, ensure_ascii=False).replace("<", "\\u003c")


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("salida", type=Path)
    a.add_argument("--version", type=Path)
    o = a.parse_args()
    version, tam = tomllib.loads((RAIZ / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["version"], None
    if o.version:
        r = json.loads(o.version.read_text("utf-8"))
        version = r["tag_name"].lstrip("v")
        tam = next(f["size"] for f in r["assets"] if f["name"] == "Raiz-instalador.exe") / 1048576

    pestañas, paneles = visor()
    sello = hashlib.sha256(b"".join((WEB / f).read_bytes() for f in ("estilo.css", "raiz.js"))).hexdigest()[:10]
    texto = (WEB / "pagina.html").read_text("utf-8")
    for clave, valor in {"iconos": (WEB / "iconos.svg").read_text("utf-8"), "pestañas": pestañas, "paneles": paneles, "ficha": ficha(version), "repo": REPO, "bajar": f"{REPO}/releases/latest/download/", "web": SITIO, "sello": sello}.items():
        texto = texto.replace("{{" + clave + "}}", valor)

    shutil.rmtree(o.salida, ignore_errors=True)
    for i, idioma in enumerate(("es", "en")):
        pagina = re.sub(r"\[\[(.*?)\|\|(.*?)\]\]", lambda m: m[1] if idioma == "es" else m[2].replace("'", "’"), texto, flags=re.S)
        mb = f"{tam:.1f} MB".replace(".", "," if idioma == "es" else ".") if tam else ""
        pagina = pagina.replace("{{version}}", f"{('Versión', 'Version')[i]} {version}{', ' + mb if mb else ''}.").replace("{{raiz}}", ("", "../")[i])
        if resto := re.findall(r"\{\{.*?\}\}|\[\[|\]\]", pagina):
            sys.exit(f"Quedan marcas sin cambiar en {idioma}: {sorted(set(resto))}")
        destino = o.salida / ("index.html" if idioma == "es" else "en/index.html")
        destino.parent.mkdir(parents=True, exist_ok=True)
        destino.write_text(pagina, "utf-8")
        (o.salida / "img" / idioma).mkdir(parents=True)
        for imagen, *_ in PAGINAS:
            for tema in ("light", "dark"):
                shutil.copy(RAIZ / f"docs/img/{idioma}/{imagen}-{tema}.webp", o.salida / "img" / idioma)
        shutil.copy(WEB / f"compartir-{idioma}.png", o.salida / "img")
    shutil.copytree(WEB / "fuentes", o.salida / "fuentes")
    for f in (WEB / "estilo.css", WEB / "raiz.js", RAIZ / "crates/raiz-gui/assets/raiz.png"):
        shutil.copy(f, o.salida)
    print(f"{SITIO}  versión {version}  {sum(f.stat().st_size for f in o.salida.rglob('*') if f.is_file()) // 1024} KB")


if __name__ == "__main__":
    main()
