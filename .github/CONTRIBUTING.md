# Cómo ayudar con Raíz

Gracias por pasarte. Puedes ayudar aunque no sepas programar. [Read this in English](#in-english).

## Sin programar

**Contar un fallo.** Abre un aviso en [Issues](https://github.com/Albeiro999/Raiz/issues/new/choose) y elige **Algo ha fallado**. Di qué hacías y qué pasó.

**Contar qué programa no quedó bien limpio.** Es lo que más ayuda. Elige **Un programa no quedó bien limpio** y cuenta tres cosas: cómo se llama el programa, de dónde lo descargaste y qué se quedó. Con eso se puede enseñar a Raíz a encontrarlo.

**Mejorar un texto o una traducción.** Si algo se lee raro o no se entiende, abre **Tengo una idea**. Copia la frase tal como sale y escribe cómo la dirías tú.

## Programar

Necesitas [rustup](https://rustup.rs). La versión de Rust la fija `rust-toolchain.toml`, así que no tienes que elegirla.

Para abrir la ventana con un Windows simulado, que no toca tu equipo y funciona también en Linux:

```bash
cargo run -p raiz-gui -- --demo
```

Las pruebas y clippy, como los lanza `ci.yml` en Linux:

```bash
cargo test --locked -p raiz-core -p raiz-cli -p raiz-gui
cargo clippy --locked -p raiz-core -p raiz-cli -p raiz-gui --all-targets -- -D warnings
```

Si cambias las dependencias, `ci.yml` mira además que la lista de licencias esté al día:

```bash
python3 tools/licencias.py --check
```

**En Linux** se prueba el motor entero con el Windows simulado, la línea de órdenes y la ventana.

**Solo en Windows** se prueba lo que habla de verdad con Windows, el instalador y la desinstalación de programas reales. Los guiones de `.github/scripts/e2e.ps1` cambian mucho el equipo: se niegan a arrancar fuera de GitHub. No los lances en tu ordenador.

### Las reglas que no se tocan

- **Pruebas, no parecidos.** Nada se marca solo sin una prueba concreta, y la prueba se enseña.
- **Si no se sabe, no se toca.** Ante un error de lectura, un permiso denegado o una ruta rara, no se propone quitar nada.
- **Lo tuyo es tuyo.** Partidas, documentos o contraseñas nunca se marcan solos, y si los quitas no caducan.
- **Lo que quita Raíz se puede devolver.** Lo que se borra para siempre, como los archivos temporales, se avisa antes.
- **Se vuelve a comprobar justo antes de borrar.** Entre buscar y pulsar pueden haber cambiado cosas.
- **Raíz nunca se cierra sin decir nada.**
- **Las cifras dicen la verdad.** «Liberado» es solo lo que de verdad ha quedado libre.

Están explicadas en el [diseño de la 1.0](../docs/dev/diseno-1.0.md) y en el [de la 1.1](../docs/dev/diseno-1.1.md).

### Cómo se escribe el código

- Los comentarios y los nombres de las pruebas, en español.
- No se usa `cargo fmt`: las líneas largas son a propósito.
- Cada `unsafe` lleva su comentario `// SAFETY:` que explica por qué es seguro.
- Todo texto que ve la gente va en español y en inglés. En los fallos del motor lo mira la prueba `todo_fallo_tiene_su_pareja_en_ingles`, en `crates/raiz-core/src/text.rs`.

### Enseñarle un programa nuevo

Hay programas que guardan sus cosas con otro nombre. Raíz prueba con el de su carpeta y el de su ejecutable. Si no basta, hay que apuntárselo:

1. Averigua en qué carpetas y claves del registro guarda lo suyo.
2. Añade una línea a la lista `KNOWN` de `crates/raiz-core/src/signs.rs`. El comentario de encima explica el formato. El nombre va como lo deja `program_key` (en `names.rs`): en minúsculas y sin versión. Si un sitio lo usan también otros programas, ponle `?` delante. Si se llama igual pero es de otro, `!`.
3. Añade el programa a la lista `POPULARES` de `crates/raiz-core/src/scan/populares_tests.rs`, con las carpetas y claves que son suyas. Para lo compartido o lo ajeno, mira las pruebas `lo_que_usan_varios_no_se_marca` y `se_llama_igual_y_es_de_otro`.
4. Pasa esas pruebas. Comprueban que cada programa encuentra lo suyo y que ninguno se lleva nada de otro:

```bash
cargo test --locked -p raiz-core populares
```

### Al mandar el cambio

GitHub lo prueba sin que hagas nada, en Linux y en un Windows de verdad, donde instala programas conocidos y los quita. Tarda alrededor de media hora.

Para tratarnos bien, lee las [normas de trato](CODE_OF_CONDUCT.md). Si es un fallo de seguridad, no lo cuentes en público: mira [cómo avisar](SECURITY.md).

---

## In English

You can help even if you don't write code.

**Without programming.** Open an [issue](https://github.com/Albeiro999/Raiz/issues/new/choose):

- **Something went wrong:** say what you were doing and what happened.
- **A program was not fully cleaned:** this helps the most. Give its name, where you downloaded it and what was left behind.
- **I have an idea:** also for a text or translation that reads badly.

**Programming.** You need [rustup](https://rustup.rs). `rust-toolchain.toml` sets the Rust version. These commands open the window on a simulated Windows, run the tests and clippy, and check the licence list (you only need that one if you change the dependencies):

```bash
cargo run -p raiz-gui -- --demo
cargo test --locked -p raiz-core -p raiz-cli -p raiz-gui
cargo clippy --locked -p raiz-core -p raiz-cli -p raiz-gui --all-targets -- -D warnings
python3 tools/licencias.py --check
```

On Linux you can test the whole engine against the simulated Windows, the command line and the window. Only Windows can test what really talks to Windows, the installer and removing real programs. Don't run `.github/scripts/e2e.ps1` on your PC: it changes a lot and only runs on GitHub.

**Rules that don't change** (explained in the [1.0](../docs/dev/diseno-1.0.md) and [1.1](../docs/dev/diseno-1.1.md) designs, in Spanish):

- Proof, not resemblance: nothing is ticked on its own without proof, and the proof is shown.
- If it isn't known, it isn't touched.
- What is yours is yours: never ticked on its own, and it never expires.
- What Raíz removes can be put back. What is deleted for good is announced first.
- Everything is checked again right before deleting.
- Raíz never closes without saying why.
- The numbers tell the truth.

**Code style.** Comments and test names are in Spanish. We don't use `cargo fmt`: long lines are on purpose. Every `unsafe` has a `// SAFETY:` comment. Every text people see is in Spanish and English; the test `todo_fallo_tiene_su_pareja_en_ingles` in `crates/raiz-core/src/text.rs` checks this for engine errors.

**Teaching it a new program** that saves its things under another name:

1. Find the folders and registry keys it uses.
2. Add a line to `KNOWN` in `crates/raiz-core/src/signs.rs` (the comment above explains the format; `?` means shared, `!` means it belongs to something else).
3. Add the program to `POPULARES` in `crates/raiz-core/src/scan/populares_tests.rs`. For shared or foreign places, follow `lo_que_usan_varios_no_se_marca` and `se_llama_igual_y_es_de_otro`.
4. Run `cargo test --locked -p raiz-core populares`.

**When you send your change**, GitHub tests it on its own, on Linux and on a real Windows that installs well-known programs and removes them. It takes about half an hour.

Please read the [ground rules](CODE_OF_CONDUCT.md). For security problems, see [how to report them](SECURITY.md).
