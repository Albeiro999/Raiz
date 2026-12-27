# Raíz 1.1: los gigas que no se ven

Documento de trabajo de la versión 1.1. Las reglas, las palabras y la imagen de [la 1.0](diseno-1.0.md) siguen valiendo enteras; aquí solo está lo que se añade.

## Intención

La 1.0 responde a «qué tengo, qué me sobra y qué dejé a medias». Pero quien abre Raíz porque se le llena el disco sigue sin saber **en qué se le va**: Windows no apunta los juegos de Epic, la lista dice que Discord ocupa 480 MB y se calla los 2 GB que guarda aparte, y de los 400 GB ocupados los programas suman 60. La 1.1 enseña esos gigas y deja quitar los que se pueden quitar.

| Pieza | En una frase |
|---|---|
| El terreno | Una página nueva, «Disco»: el disco entero dibujado como un corte de tierra, y se puede excavar |
| Hacer sitio | Se dice cuánto se quiere tener libre y Raíz propone qué quitar, con el terreno como quedará |
| Qué ha crecido | El terreno recuerda cómo estaba y dice qué ha engordado desde la otra vez |
| Lo que ocupa de verdad | Cada programa cuenta también lo que guarda fuera de su carpeta |
| Juegos de Epic | Salen en la lista y se quitan sin abrir su lanzador |
| La red para la Store | Antes de quitar una app de la Store, sus notas o partidas quedan a salvo |
| Más limpieza | Sombreadores de Steam, copias de actualizaciones, cachés de más programas, instaladores olvidados y carpetas de juegos sin dueño |
| Cada disco guarda lo suyo | Quitar un juego de 80 GB de `D:` ya no necesita 80 GB libres en `C:` |
| Brotes nuevos | Qué programas han aparecido desde la última vez que abriste Raíz |

No entra: vigilar instalaciones (1.2), borrar archivos personales desde Raíz, tocar piezas de Windows (se explica qué son y se abre la pantalla de Windows que toca), HoYoPlay, itch, Amazon y otros lanzadores sin una prueba clara de qué archivos son suyos.

## 1. Lo que ocupa de verdad

`Engine::size` sigue siendo la carpeta del programa. Se añade `Engine::data(prog, all)`: lo que guarda fuera de ella (AppData, ProgramData, `.carpeta` del perfil, `Packages\<familia>`).

- Solo cuentan las carpetas que la búsqueda de restos daría como «Es suyo» (`Confidence::High`). Lo dudoso y lo compartido no suma: si hay error, que sea por poco.
- La misma lógica que la búsqueda (`scan_files` + `scan_known`), nunca una copia: `scan::data_dirs`.
- Lo que vive dentro de otro programa es del otro; lo de otros que viva dentro se resta.
- Lo que se sabe de los demás programas (`scan::Rivals`) se calcula una vez para todos y vale unos segundos. Leer dos veces las mismas carpetas no se nota: Windows las tiene en memoria.

En pantalla, «Ocupa» es la suma. La ficha lo parte: «480 MB el programa · 1,9 GB lo que guarda», con sus carpetas. La barra de la fila tiene dos tonos. En el jardín, la raíz llega hasta la suma.

## 2. El terreno (`disk.rs`, `views/disk.rs`)

Un corte de tierra que es, de verdad, un diagrama de áreas: **el cielo es lo libre y cada capa es tan gruesa como lo que ocupa**. Dentro de cada capa, lo más grande son piedras y bulbos con su nombre; su área también es su tamaño. Un clic excava: la capa llena el terreno y enseña lo que tiene dentro; otro clic en una carpeta sigue bajando. Raíz aquí solo mira: de los programas lleva a su ficha, de las carpetas abre el Explorador.

De arriba abajo, siempre en el mismo orden:

| Capa | Qué es |
|---|---|
| Libre | El cielo |
| Tus cosas | Documentos, Imágenes, Vídeos, Música, Escritorio, Descargas, partidas guardadas y las demás carpetas de tu perfil |
| Programas | Las carpetas de los programas |
| Juegos | Las de los juegos |
| Lo que guardan los programas | AppData, ProgramData; con el nombre del programa si se sabe |
| Papelera y temporales | Papelera, `%TEMP%`, `Windows\Temp` |
| Guardado por si acaso | Lo que Raíz tiene guardado. Si no hay nada, no sale |
| Otras carpetas | Lo que hay suelto en el disco |
| Windows | Lo que queda: Windows, hibernación, memoria de reserva, puntos de restauración, el Windows anterior |

Las cifras: ocupado y libre los da Windows y son exactos. Lo demás se mide carpeta a carpeta. **La capa de Windows es el resto**, y se dice: así la suma cuadra siempre y no se cuentan dos veces los archivos que Windows tiene con dos nombres. Mientras se mide, lo que falta es roca «Por mirar».

- Cada carpeta se cuenta una vez: gana el sitio conocido más hondo (un juego dentro de Steam es del juego).
- Lo que solo está en la nube no ocupa. De un archivo comprimido o disperso cuenta lo que ocupa en el disco, no lo que dice medir.
- Un archivo con varios nombres (los de Git, pnpm o Conda) ocupa una vez. Cuenta en la primera de sus carpetas por orden alfabético, y así es la misma cada vez que se mide.
- Varios hilos, cancelable, avisa cada poco para que el dibujo crezca. No se siguen enlaces.
- Un terreno por unidad fija.
- De las cosas de Windows se dice qué son y qué se puede hacer, y se abre la pantalla de Windows que toca. Raíz no las toca.

### Qué ha crecido (`disk/memory.rs`)

«¿En qué se me ha ido el sitio?» se contesta mejor con dos medidas que con una. Al acabar de medir, Raíz guarda la del día (cada cosa y lo mayor que tiene dentro) y la compara con la de hace una semana; si no la hay, con la más vieja, que tiene que ser de un día antes por lo menos.

- Arriba de la página, lo que más ha crecido («Lo que más ha crecido desde el 3 de diciembre: Marea de Cobre +24 GB…»). Se pulsa y el terreno va allí. También en el letrero, en las listas y en `raiz-cli disk`.
- Cuánto sitio libre hay de más o de menos desde entonces, con la cifra de Windows.
- Mientras se vuelve a medir se ve cómo estaba la otra vez, y se dice: los primeros minutos ya sirven.
- Solo se cuenta desde medio giga, o desde una milésima del disco si es más.
- **Ante la duda, no ha crecido.** Un programa que al actualizarse cambia de nombre interno es el mismo. Una carpeta que cambia de dueño, de nombre o de sitio no ha aparecido: lo que falta y ocupaba lo mismo es ella.
- No se compara con otro disco que tenga la misma letra, con lo que midió otra cuenta ni con lo que se midió con otras reglas (`RULES`).
- Lleva nombres de carpetas de cada uno: se guarda donde solo llegan los administradores (`ProgramData\Raiz\disks.json`). Nada sale del equipo.

### Hacer sitio (`room.rs`, `views/disk/room.rs`)

Quien abre Raíz con el disco lleno no quiere una lista de programas: quiere 100 GB. Se dice cuánto, con los botones o arrastrando la hierba, y Raíz marca lo justo. El terreno enseña **cómo quedará**, y la columna, qué se va. Es otra forma de ver la página «Disco», no otra página.

- **Raíz solo marca** temporales, cachés, lo que guardaba por si acaso y programas olvidados (180 días o más sin abrirse según Windows y Steam, con su desinstalador, sin arrancar solos y cerrados). Un controlador, un antivirus, Java o lo de una impresora no están olvidados aunque nadie los abra: se conocen por la empresa y por el nombre (`works_unseen`), y vale igual en **Inicio** y en la lista de programas. Tampoco lo que llegó al disco hace menos de 180 días (`here_since`: la fecha de su carpeta, o la de cuando Steam lo bajó entero si fue después): Steam recuerda la última partida aunque sea de antes de volver a instalar el juego, o de otro equipo. Lo demás se ofrece sin marcar: la papelera de ese disco, sobras seguras, sobras dudosas de 50 MB o más, instaladores y los programas que sí se usan. Lo que Raíz no sabe quitar no se ofrece (piezas compartidas, el que tiene otros dentro, el que no trae un desinstalador que funcione, el que guarda algo del usuario), y al señalarlo se dice por qué.
- **Cuándo se jugó por última vez** lo dice Steam (`LastPlayed`, en el apunte de cada juego y en `userdata\<cuenta>\config\localconfig.vdf`). UserAssist no ve lo que abre otro programa, y BAM y Prefetch se olvidan: sin esto, un juego abandonado salía como «no se sabe», y uno abierto a mano hace meses y jugado desde Steam ayer podía pasar por abandonado. Vale la fecha más reciente de todas; un 0 o un día de 1970 es que no se sabe.
- **Lo del usuario no se ofrece**: ni los documentos de Temp, ni un `%TEMP%` puesto a mano, ni una sobra con algo suyo dentro, ni la carpeta de datos de un programa donde haya algo suyo.
- **El orden** para llegar a lo que se pide: lo que se vuelve a hacer solo, lo guardado y los programas olvidados, primero los que más ocupan por lo que llevan sin abrirse. Después se desmarca lo que ya sobra, empezando por lo que más se echaría en falta.
- **Las cifras**: el disco se parte en trozos según qué está dentro de qué, y cada trozo cuenta una vez, con lo primero que se lo lleve. Así, lo marcado suma justo lo prometido, y el terreno pierde ese mismo peso. Lo que se queda guardado por si acaso no se gana ahora: pasa a su capa y se dice aparte. Un programa que solo merece la pena por su caché no se marca si la caché ya se va.
- **Se cumple lo que se promete.** De un juego de Epic cuenta solo lo que puso Epic: lo demás se queda. Lo guardado por si acaso cuenta en el disco donde más ocupa, y solo se vacía desde ese: una entrada se vacía entera, y todas tienen su apunte en el de Windows. La carpeta que un programa tiene en «Archivos de programa» es él, aunque Windows no diga que vive ahí. Una prueba lo marca todo en cada disco de la demostración, lo hace y compara los bytes libres con los que se dijeron; en Windows de verdad lo comprueba `e2e/sitio.ps1`. Lo que un desinstalador deja en su carpeta no se puede saber antes: se dice al acabar.
- **Lo que toca el usuario manda**: desde que marca algo a mano, Raíz no elige más hasta que se pulse otro botón, y si la cuenta se rehace, lo suyo sigue marcado.
- **Hacerlo**: primero lo que quita Raíz y después los programas, con la misma pantalla de varios a la vez. Nada de esto borra por otro camino: son las mismas limpiezas, el mismo «quitar sobras» y los mismos desinstaladores, con sus comprobaciones.
- **Lo que cambia entre la cuenta y el botón**: se vacía solo lo guardado que se dijo, no lo que entre después. El programa que se acaba de abrir se queda. Y espera si Limpieza está trabajando, para no contar lo que se está yendo.
- `raiz-cli room` dice lo mismo sin quitar nada, con las órdenes que quitan lo marcado.

## 3. Juegos de Epic (`epic.rs`)

El lanzador clásico no apunta sus juegos en Windows. Se leen de sus apuntes, como hacen Playnite o Legendary:

- `<AppDataPath>\Manifests\*.item` (`HKLM\SOFTWARE\Epic Games\EpicGamesLauncher`, las dos vistas; si no, `ProgramData\Epic\EpicGamesLauncher\Data`).
- `ProgramData\Epic\EpicOnlineServicesShared\InstallHelper\InstalledItems\*.egi`, en los equipos donde solo existen esos.
- El lanzador nuevo sí crea su entrada en Windows (`EpicGames-<AppName>`): esos ya salían y se quitan por el lanzador. Si un juego está en los dos sitios, manda la entrada.

Un juego está instalado si su carpeta existe y dentro está su `.egstore` o su ejecutable. Los complementos (DLC) van con su juego, y también lo que se abre solo pero vive en su misma carpeta (el editor de Fortnite). Los de Ubisoft, EA o Rockstar comprados en Epic tienen su propia entrada: manda ella.

**Quitarlo lo hace Raíz**, con el lanzador y el juego cerrados, como lo haría Epic: borra los archivos que dice la lista del propio juego (`.egstore\<GUID>.manifest`) y nada más. Lo que no está en esa lista (mods, partidas, capturas) se queda y se revisa después, como siempre.

- No hace falta red: lo que ya no mide lo que dice la lista, y las partidas que han cambiado desde que se instaló, no se borran.
- Cada ruta de la lista tiene que ser relativa, sin `..`. Y no se usa para llegar a ningún archivo: Raíz recorre la carpeta del juego, sin pasar por enlaces, y mira si lo que encuentra está en la lista. La puede escribir cualquiera: no se cree.
- La carpeta pasa las mismas reglas que cualquier otra (`safety::validate_anchor`), y si otro juego dice vivir en ella no se toca.
- Los apuntes del lanzador se quitan los últimos, cuando ya no queda ningún archivo de la lista. Si algo falla a la mitad, Epic lo sigue viendo y puede repararlo.
- Si la lista no se puede leer, no se adivina: se ofrece «Quitar sin su desinstalador», que lo guarda todo por si acaso.

No se ha podido probar con una cuenta de Epic de verdad: se dice en las notas de la versión.

## 4. La red para las apps de la Store

Windows borra los datos de una app al quitarla, y no hay vuelta atrás. Antes de pedírselo, la misma red que ya se pone debajo de los desinstaladores silenciosos: cada archivo del usuario en `Packages\<familia>` recibe un segundo nombre, y después vuelve a su sitio. Se revisa como lo demás. Así también se pueden quitar varias a la vez.

Visto en un Windows de verdad: Windows borra la carpeta entera en el momento, los segundos nombres sobreviven con su contenido y sus permisos, y al volver a instalar la app encuentra las notas en su sitio. Pero la carpeta hecha de nuevo no tiene el permiso de la app, y Windows no lo arregla: la red apunta los permisos de cada carpeta y los devuelve con ella.

Si algo suyo no se puede poner a salvo, no se quita, y se dice.

Qué es suyo: lo mismo que en cualquier programa y, además, lo que alguien ha escrito o grabado (`.txt`, `.docx`, `.m4a`…) en los dos sitios donde una app guarda lo que se hace con ella (`LocalState` y `RoamingState`), si no es un registro ni un aviso. Con una sola cosa suya vuelve también lo que la acompaña (sus ajustes), pero no los temporales (`TempState`, `AC\INetCache`). Si solo tenía ajustes, no queda nada de ella.

**Las que viven en otro disco** guardan lo suyo en `D:\WpSystem\<cuenta>\AppData\Local\Packages\<familia>`, y en `Packages\<familia>` Windows solo deja una unión a cada carpeta. Visto en Windows Server 2022 y 2025:

- Al quitarla borra las dos carpetas. Lo de `D:` está cifrado con una clave de la app: un segundo nombre que se quede allí ya no se puede leer. Por eso se copia a `C:` sin cifrar (`COPY_FILE_ALLOW_DECRYPTED_DESTINATION`) y vuelve a `Packages\<familia>` como carpeta de verdad.
- Raíz sigue esas uniones y ninguna otra: solo si llevan a la misma carpeta de allí. Si el usuario puso la suya, Windows quita el enlace y deja lo de detrás.
- Si se vuelve a instalar en `C:`, la app lo encuentra. En `D:`, Windows Server 2022 lo respeta, pero el 2025 (como Windows 11 24H2) vacía la carpeta: se avisa.
- Si su disco no está puesto no se sabe qué guarda, y no se quita.
- Lo que estuviera abierto se queda en `D:`: sale en el informe y no cuenta como liberado.

## 5. Limpieza

Nuevos grupos de temporales (para siempre, se vuelven a crear solos):

| Grupo | Dónde | De serie |
|---|---|---|
| Sombreadores de los juegos de Steam | `steamapps\shadercache` de cada biblioteca, con Steam cerrado | sin marcar |
| Descargas a medias de Steam | `steamapps\downloading`, `temp`, `workshop\downloads`, `workshop\temp`; solo con Steam cerrado y sin nada pendiente en ningún manifiesto | sin marcar |
| Copias de actualizaciones para otros equipos | Optimización de distribución, con la orden de Windows (`Delete-DeliveryOptimizationCache`) | marcado |
| Instaladores de controladores | se añade `ProgramData\NVIDIA Corporation\Downloader`, sin `config` ni `status.json` | como hoy |
| Cachés de más programas | Epic, NuGet, Cargo, Gradle, Adobe (Media Cache) | sin marcar |

Nuevas sobras (recuperables, **nunca marcadas de serie**):

- **Carpetas de juegos sin dueño**: en `steamapps\common` de una biblioteca donde ningún manifiesto la nombra. Todas las bibliotecas tienen que estar y leerse enteras; nunca `Steamworks Shared` ni `Steam Controller Configs`, ni una en la que se haya abierto o escrito algo en el último mes: puede ser de otro Windows, o estar copiándose.
- **Juegos de Epic que su lanzador no conoce**: carpetas con el `.egstore` de Epic que ningún apunte nombra. Si un solo apunte no se entiende, no se dice nada. Igual que con las de Steam, nunca una en la que se haya abierto o escrito algo en el último mes.
- **Mods de Steam sin su juego**: `workshop\content\<id>` de un juego que no está en ninguna biblioteca.
- **Instaladores en Descargas**: por su contenido (MSI, Inno Setup, NSIS, WiX), no por su nombre, y con más de 30 días y sin abrir en ese tiempo. Si el programa que instalan ya está, se dice. No son «tuyos» (se vuelven a descargar), pero están en tu carpeta: los eliges tú.

## 6. Cada disco guarda lo suyo

Lo de otro disco se guardaba copiándolo a `C:`: para un juego de 80 GB en `D:` hacían falta 80 GB libres en `C:`, y un buen rato. Ahora se queda en su disco y guardarlo es cambiarle el nombre: es inmediato y no ocupa más.

- Va a `X:\$Raiz\<código>\<n>\<nombre>`, oculta y solo para Windows y los administradores. Se hace cuando hace falta y se quita al vaciarse. El manifiesto sigue en `C:` y apunta el número de serie del disco.
- Si en ese disco no hay permisos (exFAT) o no deja mover, se copia a `C:` como antes, si cabe y aún queda 1 GB libre. Si no, no se quita, y se dice cuánto falta.
- El disco se reconoce por lo que guarda y por su número de serie, no por su letra: lo devuelto vuelve a ese disco.
- Sin él no se puede devolver, no caduca y no se da por vaciado. Si se manda borrar, se borra lo que haya en `C:` y deja de salir; lo suyo se borra al abrir Raíz con ese disco puesto.
- Cada disco escribe a su ritmo. Antes de apuntar en uno que algo ya está en el otro, el otro lo tiene a salvo (`settle`). Así, se vaya la luz cuando se vaya, no queda nada guardado que ninguna entrada nombre.
- La red de los desinstaladores hace lo mismo: el segundo nombre de cada archivo está en su propio disco, y da igual lo que ocupe.
- La 1.0 no entiende las entradas que tienen algo en otro disco, y lo dice sin tocarlas. Las demás, sí.
- El desinstalador de Raíz también vacía esas carpetas, y solo lo que nombra alguna entrada suya.

## 7. Brotes nuevos

Raíz apunta qué programas había la última vez. Los que aparecen después brotan en el jardín, pequeños, con «Nuevo desde el 20 de diciembre». No juzga: a veces un instalador trae a otros consigo y así se ven. La primera vez no hay brotes. No cuenta una actualización ni una app que cambia de versión.

## 8. Pruebas

Además de lo de siempre (motor en Linux con el Windows simulado, Windows estricto, revisores que intentan romperlo):

- `e2e/epic.ps1`: juego de Epic inventado (apuntes, `.egstore` con una lista de verdad, mod y partida dentro) que se quita; su vecino queda idéntico.
- `e2e/store.ps1`: dos apps empaquetadas y firmadas, con notas dentro: se quitan, las notas siguen con los permisos de la app, y al volver a instalarla las ve y escribe en ellas.
- `e2e/disco.ps1`: el terreno de la máquina de GitHub: suma lo que Windows dice, cada cosa sembrada sale en su capa, se mide cuánto tarda y, con una medida de hace diez días, se dice justo lo que ha crecido.
- `e2e/steam.ps1`: dos bibliotecas falsas con un juego, una carpeta sin dueño y sombreadores, y la última partida según el apunte del juego y según la cuenta.
- `e2e/otrodisco.ps1`: un juego de 3 GB en `D:` que se guarda sin gastar `C:` y vuelve con sus permisos; una partida que se lleva su desinstalador y vuelve siendo el mismo archivo; y dos discos de mentira, uno que cambia de letra y se desenchufa y otro en exFAT.
- `e2e/sitio.ps1`: ocho programas en `D:`, cada uno con una razón para salir marcado, sin marcar o no salir, más algo guardado y algo en la papelera. Se comprueba qué propone `raiz-cli room`, que solo mira, y que al quitar lo marcado `D:` queda con los bytes prometidos. Y una vez el disco de Windows, para leer qué dice de un equipo de verdad.
- `cargo test -- --ignored vaciar_la_de_un_disco`: se vacía la papelera de `D:` y la de `C:` no cambia. Solo en GitHub.
