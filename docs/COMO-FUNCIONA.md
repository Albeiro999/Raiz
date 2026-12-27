# Cómo funciona Raíz

[Read this in English](HOW-IT-WORKS.md)

Raíz quita un programa y lo que dejó repartido por el equipo. Para no llevarse nada que no toca sigue una regla: **pruebas, no parecidos**. Cada cosa que encuentra lleva escrito por qué cree que es de ese programa, y solo se marca sola la que está demostrada.

## Qué pasa cuando quitas un programa

1. **Toma nota.** Antes de tocar nada apunta la carpeta del programa, sus archivos `.exe`, cuándo se instaló y si arranca con Windows. Después de desinstalar ya no se podría saber.
2. **Usa su desinstalador.** Es el del propio programa y es el que mejor lo conoce. Raíz espera a que termine de verdad: sigue a los ayudantes que abre y no se queda esperando al navegador o al lanzador que deje abierto.
3. **Busca los restos** en los sitios de la tabla de abajo.
4. **Te los enseña.** Un resumen con pocos grupos, y al desplegarlos cada ruta con su «¿Por qué?».
5. **Los quita y los guarda.** Todo se mueve a una carpeta de Raíz, de donde puede volver a su sitio con un botón.

Si el desinstalador ya no existe o no funciona, **Quitar sin su desinstalador** hace los mismos pasos menos el segundo.

Las **apps de la Store** las quita Windows, y con ellas todo lo que guardaban. Por eso Raíz pone antes a salvo lo que sea tuyo (notas, grabaciones, partidas) y después lo devuelve a su sitio: si vuelves a instalar la app, lo encuentra. Si no lo puede poner a salvo, no la quita, y te lo dice.

Con las que instalaste en otro disco pasa lo mismo, pero lo tuyo vuelve al disco de Windows: en el otro está cifrado con una clave que se va con la app. Si la instalas de nuevo en ese otro disco, Windows 11 puede vaciar su carpeta, y Raíz te avisa para que antes copies lo tuyo a otro sitio.

Windows se guarda además una copia de las que trae de fábrica, por si creas otra cuenta, y también la de cualquier app que tuviera una cuenta ya borrada. Si nadie más la usa, Raíz borra esa copia. Las cuentas que crees después no traerán la app: se instala gratis desde la Store. Si la usa otra cuenta del equipo, sus archivos se quedan, y te lo dice.

Muchos **juegos de Epic** no salen en la lista de Windows. Raíz los encuentra en los apuntes de su lanzador y los quita sin abrirlo: borra los archivos que puso Epic, que están en una lista dentro de la carpeta del juego, y nada más. Esos no los guarda: para volver a jugar hay que bajarlos otra vez. Tus mods y tus partidas se quedan y los revisas después. Si esa lista no se puede leer, Raíz no adivina: te ofrece quitar la carpeta entera, y entonces la guarda por si acaso. Los que sí salen en la lista de Windows, y los de Steam, Ubisoft o EA, se los pide a su lanzador.

## Dónde busca

| Sitio | Qué encuentra |
|---|---|
| Archivos de programa, AppData, ProgramData, Documentos y carpetas `.algo` | Carpetas del programa o de su fabricante |
| Menú Inicio y escritorio | Accesos directos que lo abren, y los iconos de los juegos |
| Registro | Sus ajustes, su entrada en la lista de programas, `App Paths` y los datos que guardó Windows Installer |
| Tipos de archivo y botón derecho | Extensiones asociadas, opciones del menú y componentes COM |
| Arranque | Entradas de inicio, servicios y tareas programadas |
| Red | Reglas del cortafuegos para sus archivos |
| Variable PATH | Carpetas suyas |
| Navegadores | Los conectores que instaló para Chrome, Edge o Firefox |
| Lo que Windows apunta aparte | Iconos de la bandeja, permisos de cámara y micrófono, gráficos preferidos, barra de juegos, informes de cuelgues, orígenes del Visor de eventos, «Abrir con» y rastros de uso |

## Qué cuenta como prueba

| En pantalla | Cuándo | ¿Se marca sola? |
|---|---|---|
| **Es suyo** | Está en su carpeta, apunta a ella, ejecuta un archivo suyo, lo apuntó Windows al instalarlo, se llama igual que el programa o que su carpeta, o es donde se sabe que guarda sus cosas | Sí |
| **Parece suyo** | El nombre es corto o corriente, solo coincide la primera palabra, o se creó a la vez que el programa | No |
| **No es seguro** | El nombre se parece y no hay nada más | No |

Un nombre igual no siempre basta. `Google\Chrome` no es de «Chrome Remote Desktop», la carpeta de Blender 3.6 no es de Blender 4.1 y la de «Foo Beta» no es de «Foo».

Y hay programas que usan otro nombre: Visual Studio Code guarda sus ajustes en `Code` y «Logitech G HUB» en `LGHUB`. Raíz lo saca de cómo se llaman su carpeta y su ejecutable y, para los más conocidos, de una lista. Una prueba instala más de cien programas a la vez y comprueba que cada uno encuentra todo lo suyo y ninguno enseña nada de otro.

## Lo que nunca toca

- **Windows**, sus carpetas y sus claves.
- **Lo que usa otro programa instalado.** Se queda en su sitio y Raíz te dice cuál es.
- **Las carpetas compartidas**, como las de complementos de audio, o la de un fabricante con más programas dentro.
- **Tus carpetas.** La de usuario, Documentos, Descargas, OneDrive o AppData nunca se quitan. Dentro solo propone la del propio programa y, si está en Documentos, sin marcar.
- **Lo tuyo.** Partidas guardadas, notas, proyectos, marcadores, contraseñas, servidores, correo, mensajes, carteras y documentos salen en su propia sección, sin marcar. También lo que hiciste con él: las escenas de OBS, los perfiles de un Stream Deck o tus pinceles. Raíz conoce más de ciento cincuenta sitios donde los programas guardan cosas así. Si decides quitarlos se guardan hasta que los borres tú, salvo que en **Ajustes** hayas activado «Borrar para siempre». Si al lado hay una caché grande, de las que el programa vuelve a hacer solo, esa sí se marca, aparte.
- **Lo que no puede leer.** Un permiso denegado, un disco que no está o una ruta rara significan «no se sabe», y entonces no se propone.

Las reglas se comprueban al buscar y otra vez justo antes de quitar.

## Cómo se deshace

Lo quitado del disco de Windows va a `C:\ProgramData\Raiz\quarantine\<código>`:

```text
manifest.json   qué se quitó, de dónde y en qué estado está
files\          archivos y carpetas
reg\            claves del registro y servicios
tasks\          tareas programadas
```

Lo de otro disco se queda en ese disco, en `D:\$Raiz\<código>`: guardar un juego de 80 GB es inmediato y no llena `C:`. Si un disco no lo permite, como los que están en exFAT, se copia al de Windows. Y si ahí no cabe, no se quita, y te dice cuánto sitio falta.

Esas carpetas solo las pueden abrir Windows y los administradores del equipo.

- Cada paso se anota **antes** de darlo. Si se va la luz a mitad de camino, lo que falta se puede devolver igual.
- Al devolver nunca se pisa nada más nuevo. Si reinstalaste el programa y ya tiene otros ajustes, los de ahora se quedan y los antiguos siguen guardados.
- A los 7 días, o los que elijas, Raíz avisa y lo borra la siguiente vez que la abras, con un día de margen. Lo que tiene cosas tuyas no: espera a que lo borres tú. Lo que guardó otra cuenta del equipo espera a que Raíz se abra desde ella.
- Si el disco donde está guardado algo no está puesto, espera: ni se pierde ni caduca. Da igual que vuelva con otra letra. Si lo mandas borrar sin él, se borra la próxima vez que abras Raíz con ese disco puesto.
- El espacio se libera cuando se borra lo guardado. Mientras tanto Raíz lo cuenta aparte.

El punto de restauración es otra red, y es de Windows: devuelve todo el sistema a como estaba. Windows hace uno al día como mucho, y a veces dice que lo ha hecho y no es verdad: Raíz lo comprueba y te lo cuenta.

Hay cuatro cosas que no se pueden deshacer: los archivos temporales de **Limpieza**, lo de la papelera si la vacías, los archivos que puso Epic en un juego suyo, que se vuelven a descargar, y todo lo que quites con el borrado definitivo de **Ajustes**. Siempre se avisa antes.

## Las demás páginas

**Disco.** Lo ocupado y lo libre los dice Windows. Lo demás lo mide Raíz carpeta a carpeta y lo reparte en capas: tus cosas, programas, juegos, lo que guardan los programas, papelera y temporales, lo guardado por si acaso y otras carpetas. Lo que falta hasta llegar a lo ocupado es de Windows: sus archivos, la hibernación, la memoria de reserva, los puntos de restauración… Por eso la suma cuadra siempre. De cada cosa cuenta lo que ocupa de verdad: lo que solo está en la nube no ocupa, y un archivo con varios nombres cuenta una vez. Aquí solo se mira: para quitar algo te lleva al programa, a la carpeta o a la pantalla de Windows que toca, o pulsas **Hacer sitio**.

**Hacer sitio.** Dices cuánto quieres tener libre y Raíz marca lo justo para llegar. Por su cuenta solo marca cuatro cosas: los archivos que ya no sirven, las cachés, lo que ella misma guardaba por si acaso (menos lo tuyo) y los programas que, según Windows y Steam, llevas 180 días o más sin abrir, si no arrancan solos ni están abiertos. Un controlador, un antivirus, Java o el programa de la impresora trabajan sin que nadie los abra: esos no los marca, y te lo dice. Tampoco lo que llegó al disco hace menos de 180 días, como un juego que acabas de instalar otra vez: lo mira en la fecha de su carpeta y en lo que apunta Steam. Las cuatro van en ese orden, y de los programas primero los que más ocupan y más tiempo llevan sin usarse. Si uno basta, no marca los demás. La papelera de ese disco, las sobras, los instaladores y los programas que sí usas también salen, pero los marcas tú.

Lo tuyo no sale: ni documentos, ni partidas, ni las carpetas donde las hay. Tampoco los programas que hay que mirar antes de quitarlos: los que tienen otro dentro de su carpeta, los que no traen un desinstalador que funcione y los que guardan algo tuyo en su propia carpeta. Señala uno en el dibujo y te dice por qué.

El dibujo y las cifras enseñan cómo quedará el disco antes de tocar nada. Lo que está dentro de otra cosa, como la caché de un programa, cuenta una sola vez. Lo que se va a guardar por si acaso no cuenta como ganado, porque sigue ocupando hasta que se vacía: se dice aparte. Al final puede variar un poco, porque lo que un desinstalador se deja en su carpeta solo se ve cuando acaba.

Antes de empezar te pregunta, con todo lo que va a hacer. Primero limpia y después quita los programas, uno detrás de otro, igual que cuando los eliges en la lista. De lo guardado vacía solo lo que te dijo: lo que se guarde por el camino se queda. Y si entretanto abres un programa que llevabas meses sin abrir, ese no se toca.

**Qué ha crecido.** Al acabar de medir, Raíz apunta cómo está el disco, y las veces siguientes lo compara con lo de hace una semana. Cuenta lo que ha engordado medio giga o más (en un disco de 2 TB, dos gigas o más). Ante la duda se calla: algo que solo ha cambiado de nombre, de sitio o de dueño no ha crecido. Esos apuntes no salen de tu equipo.

**Sobras de programas que ya no están.** Accesos directos, entradas de arranque, tareas, servicios y entradas de la lista de programas que apuntan a algo que ya no existe. También las carpetas de programas que Windows recuerda haber abierto y que ya no están, los juegos que Steam o Epic ya no tienen apuntados, los mods de un juego que quitaste y los instaladores que siguen en Descargas. Lo que apunta a algo que ya no existe sale marcado. Las carpetas, los juegos, los mods y los instaladores, nunca; y un juego o un instalador que se haya usado en el último mes ni se enseña. Si aparece una biblioteca de Steam entera, puede ser la de otro Windows que tengas en ese disco: míralo antes de marcarla.

**Archivos temporales.** Una lista cerrada de sitios. En las carpetas temporales solo entra lo que lleva 7 días sin cambios, no está en uso y no lo nombra nada que tenga que ejecutarse. Si aparece un documento, va aparte y sin marcar. También las cachés de los navegadores y de otros programas y los sombreadores de los juegos: se vuelven a hacer solos, y tampoco se marcan. Lo de un programa que está abierto no se toca.

**Arranque.** Usa los mismos interruptores que Windows: lo que apagues aquí sale apagado también en el Administrador de tareas (o en el Programador de tareas, si es una tarea) y se puede volver a encender. El programa que ya esté abierto sigue abierto hasta que lo cierres. Los servicios solo se enseñan.

**Lo que ocupa.** Raíz mide la carpeta del programa y lo que guarda fuera de ella, que a veces es más, y te enseña las dos cifras. De lo de fuera solo suma lo que es suyo sin duda. Si no sabe dónde está el programa, usa lo que declaró su instalador.

**Programas nuevos.** Raíz apunta qué programas había la última vez que la abriste, y los que aparecen después salen como brotes. Una actualización no cuenta. No quiere decir que sean malos, solo que no estaban.

**Último uso.** Sale de lo que Windows apunta cuando abres un programa. De lo que abres desde Steam se olvida pronto, así que en esos juegos Raíz mira también cuándo jugaste según Steam. Si no lo sabe nadie, pone «Sin datos» y no lo cuenta como olvidado.

## Permisos

Raíz pide permisos de administrador porque muchos programas se instalan para todo el equipo. A cambio se protege de que otro programa la engañe: antes de mover o borrar comprueba que la carpeta es la que dice ser y la sujeta para que nadie la cambie por otra, y no se fía de los enlaces que no puso un administrador. Los desinstaladores que son solo de un usuario se ejecutan con los permisos de ese usuario.

Se conecta a Internet para una sola cosa: preguntar a GitHub si hay una versión nueva, una vez al día. No envía nada sobre tu equipo y se apaga en **Ajustes**.

## Lo que deja Raíz en tu equipo

| Dónde | Qué |
|---|---|
| `%APPDATA%\Raiz` | Tus ajustes |
| `%LOCALAPPDATA%\Raiz` | El archivo de registro, para saber qué pasó si algo falla |
| `C:\ProgramData\Raiz` | Lo guardado por si acaso, el historial, y cómo estaban tus programas y tus discos la última vez |
| `D:\$Raiz`, y lo mismo en otros discos | Lo guardado por si acaso que era de ese disco. Está oculta, y solo existe mientras guarda algo |

Su desinstalador se lo lleva todo. Si aún hay algo guardado por si acaso, te pregunta antes. Conecta primero los discos en los que guardó algo: a uno que no está puesto no puede llegar, y ahí se quedaría.

## Lo que no hace

No quita por su cuenta controladores ni componentes de Windows, no «limpia el registro» en general y no promete acelerar el equipo. Esas cosas rompen más de lo que arreglan. Si un controlador trae su propio desinstalador, como los de NVIDIA, sale en la lista y lo decides tú.

Tampoco manda en lo que hace el desinstalador de cada programa. Algunos, como el de Notepad++, borran también los ajustes y tus notas si se les pide que no pregunten. Contra eso Raíz pone una red: antes de abrirlo en silencio guarda lo tuyo, sin copiarlo ni ocupar más sitio, y si el desinstalador lo borra lo devuelve a donde estaba, aunque dejes de esperar o se vaya la luz a la mitad. Si no lo puede guardar, no lo abre. Con sus ventanas es distinto: ahí te pregunta él, y vale lo que le contestes.

Y avisa. Si en la carpeta del programa hay partidas, notas o documentos tuyos, te lo dice antes y te abre la carpeta para que los copies. Cuando quitas varios a la vez, ese lo deja para que lo hagas aparte.

## Cómo se prueba

El motor trabaja contra una descripción de Windows (registro, archivos y servicios) que en las pruebas se sustituye por un Windows simulado. Así se comprueban casos difíciles: programas que comparten carpeta, cortes de luz en cada paso, discos llenos o archivos abiertos por otro programa.

Además, con cada cambio GitHub abre Raíz en un Windows de verdad, instala programas conocidos, los quita y comprueba qué queda y que lo devuelto está igual. Ahí también quita apps de la Store con notas dentro, mide discos enteros y desenchufa un disco con cosas guardadas. Los juegos de Steam y de Epic de esas pruebas son inventados. Las reglas completas están en el diseño de la [1.0](dev/diseno-1.0.md) y de la [1.1](dev/diseno-1.1.md).
