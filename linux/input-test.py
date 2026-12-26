#!/usr/bin/env python3
"""Prueba con teclado y ratón reales en el escritorio virtual: linux/desktop.sh linux/input-test.py BINARIO CARPETA [pestanas]"""
import os, re, socket, struct, subprocess as sp, sys, threading, time
binary, out = sys.argv[1:3]
os.makedirs(out, exist_ok=True)
os.chdir(os.environ["HOME"])
W = os.environ["HOME"]
open(".bash_profile", "w").write("PS1='$ '; echo si > listo\n")
# Primero, la vista clásica; las tarjetas tienen su parte al final.
os.makedirs(".config/antterm"); open(".config/antterm/config", "w").write("command-cards = false\nkeybind = f7=next_command\n")
# Un navegador de mentira: apunta la dirección que le piden abrir.
os.makedirs(".local/share/applications"); open("navegador", "w").write(f'#!/bin/sh\necho "$1" > {W}/abierto\n'); os.chmod("navegador", 0o755)
open(".local/share/applications/prueba.desktop", "w").write(f"[Desktop Entry]\nType=Application\nName=Prueba\nExec={W}/navegador %u\nMimeType=x-scheme-handler/https;\n")
open(".local/share/applications/mimeapps.list", "w").write("[Default Applications]\nx-scheme-handler/https=prueba.desktop\n")
bad = 0

def key(*a): sp.run(["wtype", *a], check=True); time.sleep(0.12)
def say(s): key("-d", "2", s)
def enter(s): say(s); key("-k", "Return")
def combo(mods, k):
    a = []
    for m in mods.split("+"): a += ["-M", m]
    a += ["-k", k] if len(k) > 1 else [k]
    for m in mods.split("+"): a += ["-m", m]
    key(*a); time.sleep(0.25)
class Client:
    """Cliente Wayland mínimo. Los objetos globales que pide quedan con los números 4, 5…"""
    def __init__(self, *wanted):
        self.s = socket.socket(socket.AF_UNIX); self.s.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))
        self.send(1, 1, struct.pack("=I", 2)); self.send(1, 0, struct.pack("=I", 3))  # registro y sincronización
        data, names = b"", {}
        while True:
            data += self.s.recv(65536); done = False
            while len(data) >= 8 and len(data) >= (n := struct.unpack("=I", data[4:8])[0] >> 16):
                obj, op = struct.unpack("=I", data[:4])[0], struct.unpack("=I", data[4:8])[0] & 0xFFFF
                if obj == 2 and op == 0:
                    name, size = struct.unpack("=II", data[8:16]); names[data[16:15 + size].decode()] = name
                done |= obj == 3; data = data[n:]
            if done: break
        for i, name in enumerate(wanted): self.send(2, 0, struct.pack("=I", names[name]) + self.string(name) + struct.pack("=II", 1, 4 + i))
    def send(self, obj, op, body): self.s.sendall(struct.pack("=II", obj, (len(body) + 8) << 16 | op) + body)
    def string(self, t): b = t.encode() + b"\0"; return struct.pack("=I", len(b)) + b.ljust(-(-len(b) // 4) * 4, b"\0")
class Pointer(Client):
    """Un ratón virtual."""
    def __init__(self): super().__init__("zwlr_virtual_pointer_manager_v1"); self.send(4, 0, struct.pack("=II", 0, 5)); self.at = (0, 0)
    def now(self): return int(time.time() * 1000) & 0xFFFFFFFF
    def frame(self, gap=0.04): self.send(5, 4, b""); time.sleep(gap)
    def set(self, x, y, gap=0.04): self.at = (x, y); self.send(5, 1, struct.pack("=IIIII", self.now(), x, y, 1280, 800)); self.frame(gap)
    def move(self, dx, dy): self.set(self.at[0] + dx, self.at[1] + dy)
    def button(self, b, down, gap=0.04): self.send(5, 2, struct.pack("=III", self.now(), {"button1": 272, "button3": 273, "button2": 274}[b], down)); self.frame(gap)
    def press(self, b): self.button(b, 1)
    def release(self, b): self.button(b, 0)
    def wheel(self, n): self.send(5, 5, struct.pack("=I", 0)); self.send(5, 7, struct.pack("=IIii", self.now(), 0, n * 15 * 256, n)); self.frame()
    def touch(self, *steps, end=True, source=1, gap=0.04):
        """Dedos sobre el trackpad: cada paso, en píxeles (> 0, hacia abajo). Al final se levantan."""
        for d in steps: self.send(5, 5, struct.pack("=I", source)); self.send(5, 3, struct.pack("=IIi", self.now(), 0, int(d * 256))); self.frame(gap)
        if end: self.lift()
    def slow(self, *steps):
        """Con los dedos quietos antes de levantarlos: sin inercia."""
        self.rest(*steps); self.lift()
    def rest(self, *steps): self.touch(*steps, end=False); time.sleep(0.3)
    def lift(self, gap=0.04): self.send(5, 5, struct.pack("=I", 1)); self.send(5, 6, struct.pack("=II", self.now(), 0)); self.frame(gap)
class InputMethod(Client):
    """Un método de entrada como los de verdad (zwp_input_method_v2): se queda con las teclas y escribe «á» con ´ y a."""
    def __init__(self):
        super().__init__("wl_seat", "zwp_input_method_manager_v2"); self.seen, self.serial, self.keys = [], 0, 6
        self.send(5, 0, struct.pack("=II", 4, 6)); threading.Thread(target=self.run, daemon=True).start(); time.sleep(0.3)
    def grab(self): self.keys += 1; self.send(6, 5, struct.pack("=I", self.keys)); time.sleep(0.3)
    def release(self): self.send(self.keys, 0, b""); time.sleep(0.3)
    def run(self):
        data, fds, names = b"", [], {}
        while True:
            try: more, new, _, _ = socket.recv_fds(self.s, 65536, 8)
            except OSError: return
            if not more: return
            data += more; fds += new
            while len(data) >= 8 and len(data) >= (n := struct.unpack("=I", data[4:8])[0] >> 16):
                obj, op, body, data = struct.unpack("=I", data[:4])[0], struct.unpack("=I", data[4:8])[0] & 0xFFFF, data[8:n], data[n:]
                if obj == 6 and op == 5: self.serial += 1
                elif obj == self.keys > 6 and op == 0:
                    fd = fds.pop(0); keymap = os.pread(fd, struct.unpack("=II", body)[1], 0).decode(); os.close(fd)
                    codes = dict(re.findall(r"<(\w+)>\s*=\s*(\d+)", keymap))
                    names = {int(codes[k]): {"0xfe51": "dead_acute", "0x61": "a"}.get(v, v) for k, v in re.findall(r"key\s*<(\w+)>\s*{\s*\[\s*(\w+)", keymap) if k in codes}
                elif obj == self.keys > 6 and op == 1 and struct.unpack("=IIII", body)[3]:
                    self.seen.append(names.get(struct.unpack("=IIII", body)[2] + 8)); last = self.seen[-2:]
                    if last[-1] == "dead_acute": self.send(6, 1, self.string("´") + struct.pack("=ii", 2, 2))
                    elif last == ["dead_acute", "a"]: self.send(6, 0, self.string("á"))
                    self.send(6, 3, struct.pack("=I", self.serial))
    def stop(self): self.s.shutdown(socket.SHUT_RDWR); self.s.close(); time.sleep(0.3)
def cursor(what, *a): getattr(pointer, what)(*a)
def click(x, y, n=1, b="button1"):
    cursor("set", x, y)
    for _ in range(n): cursor("press", b); cursor("release", b)
    time.sleep(0.25)
def shot(n): time.sleep(0.3); sp.run(["grim", f"{out}/{n}.png"], check=True)
def grab(x, y, w, h):
    """Píxeles de una zona de la pantalla, por filas."""
    d = sp.run(["grim", "-t", "ppm", "-g", f"{x},{y} {w}x{h}", "-"], check=True, capture_output=True).stdout
    d = d[-w * h * 3:]; return [d[i:i + w * 3] for i in range(0, len(d), w * 3)]
# La marca de posición, en el borde derecho, solo se ve lejos del final. El puntero no pasa por estas zonas.
def at_end(): return len(set(grab(1274, 48, 3, 750))) == 1
def end_after():
    """Segundos hasta que se ve el final; como mucho, 5."""
    start = time.time()
    while not at_end() and time.time() < start + 5: time.sleep(0.01)
    return time.time() - start
def text(): return grab(8, 48, 200, 750)
def same(a, b): return all(abs(x - y) < 3 for p, q in zip(a, b) for x, y in zip(p, q))
def moved(a, b, n):
    """Si `b` es `a` corrido `n` píxeles hacia abajo, sin contar los bordes de la rejilla."""
    return same(a[25:680], b[25 + n:680 + n]) and not same(a[25:680], b[25:680])
def read(f):
    try: return open(os.path.join(W, f)).read().strip().strip("\x1b")
    except OSError: return ""
def check(name, f):
    global bad
    end = time.time() + 5
    while not (ok := f()) and time.time() < end: time.sleep(0.05)
    print("✓" if ok else "✗", name, flush=True); bad += not ok

# Un teclado siempre conectado: al aparecer uno nuevo se perdería la primera tecla de cada orden.
keyboard = sp.Popen(["wtype", "-s", "600000"]); pointer = Pointer(); pointer.set(600, 700); time.sleep(0.3)
def launch(**env):
    for f in ("listo", "arranque"): open(f, "w").close()
    app = sp.Popen([binary, "-d", W], stderr=open(W + "/app.log", "a"), env={**os.environ, **env})
    end = time.time() + 20  # el shell avisa cuando arranca; antes se perderían las teclas
    while read("listo") != "si" and time.time() < end: time.sleep(0.05)
    time.sleep(1)
    # sway no da el foco a un teclado virtual hasta que pulsa algo, y esas primeras teclas se pierden:
    # se repite una orden hasta que llega. Desde ahí, cualquier tecla perdida cuenta como fallo.
    end = time.time() + 15
    while read("arranque") != "si" and time.time() < end: combo("ctrl", "u"); enter("echo si > arranque"); time.sleep(0.3)
    return app
def finish():
    keyboard.kill(); print(open(W + "/app.log").read()[-1500:]); print("fallos:", bad); sys.exit(bad > 0)
def tabs():
    """Pestañas en vertical. La lista empieza en y = 51 y cada una mide 30 píxeles."""
    open(".config/antterm/config", "w").write("command-cards = false\ntab-position = left\nkeybind = f8=toggle_tab_pin\n")
    app = launch(); enter("tty > p1"); check("pestañas: la primera", lambda: read("p1").startswith("/dev/pts/"))
    combo("ctrl+shift", "t"); time.sleep(0.6); enter("tty > p2"); check("pestañas: la segunda", lambda: read("p2") not in ("", read("p1")))
    click(80, 66, 2); time.sleep(0.3); shot("q-renombrar"); say("servidor"); key("-k", "Return"); time.sleep(0.3)
    enter("tty > p3"); check("doble clic renombra y el foco vuelve a su terminal", lambda: read("p3") == read("p1"))
    click(80, 66, 2); time.sleep(0.3); say("mal"); key("-k", "Escape"); enter("echo $((2+1)) > p4"); check("Escape cancela y devuelve el foco", lambda: read("p4") == "3")
    cursor("set", 80, 66); cursor("press", "button1"); [cursor("move", 0, 10) for _ in range(5)]; cursor("release", "button1"); time.sleep(0.4)
    combo("alt", "1"); time.sleep(0.3); enter("tty > p5"); check("arrastrar reordena", lambda: read("p5") == read("p2"))
    click(80, 96, 1, "button3"); time.sleep(0.4); shot("r-menu-pestana"); key("-k", "Escape"); time.sleep(0.4)
    enter("tty > p9"); check("cerrar el menú devuelve el foco", lambda: read("p9") == read("p2"))
    click(80, 96, 1, "button3"); time.sleep(0.4); click(130, 117); time.sleep(0.5); say(" api"); key("-k", "Return"); time.sleep(0.4)
    shot("s-pestanas"); click(1129, 23); time.sleep(0.5); shot("w-menu-ventana"); key("-k", "Escape"); time.sleep(0.4)
    enter("echo $((5+2)) > p10"); check("cerrar el menú de la ventana devuelve el foco", lambda: read("p10") == "7")
    click(1129, 23); time.sleep(0.4); click(1040, 145); time.sleep(0.6); shot("x-submenu"); click(1040, 115); time.sleep(0.6); shot("y-renombrar-menu"); say("web"); key("-k", "Return"); time.sleep(0.3); enter("tty > p6"); check("el menú renombra", lambda: read("p6") == read("p2"))
    click(180, 96); time.sleep(0.5); combo("alt", "9"); time.sleep(0.3); enter("tty > p11"); check("la × cierra una pestaña sin elegirla antes", lambda: read("p11") == read("p2")); shot("s2-cerrada")
    cursor("set", 200, 500); cursor("press", "button1"); [cursor("move", 20, 0) for _ in range(5)]; cursor("release", "button1"); time.sleep(0.4); shot("t-ancho")
    key("-k", "F8"); enter("cd /usr/share; tty > ~/p7"); time.sleep(1); combo("ctrl+shift", "q")
    state = lambda: read(".local/state/antterm/tabs")
    def closed():
        try: return app.wait(5) == 0
        except sp.TimeoutExpired: return False
    check("al salir, la fijada queda guardada", lambda: closed() and "/usr/share" in state())
    app = launch(); check("al volver sigue guardada", lambda: "/usr/share" in state())
    combo("alt", "1"); time.sleep(0.4); enter("pwd > ~/p8"); check("vuelve en su carpeta", lambda: read("p8") == "/usr/share"); shot("u-fijada")
    app.kill(); app.wait()
    # Un shell que no arranca: la tecla que pide el aviso cierra las pestañas, pero la fijada sigue guardada.
    settings = open(".config/antterm/config").read(); open(".config/antterm/config", "w").write(settings + "command = /bin/false\n")
    app = sp.Popen([binary, "-d", W], stderr=open(W + "/app.log", "a")); time.sleep(3); shot("u2-sin-shell")
    for _ in range(8):
        if app.poll() is None: sp.run(["wtype", "x"]); time.sleep(0.4)
    check("si su shell falla al abrir, sigue guardada", lambda: closed() and "/usr/share" in state())
    if app.poll() is None: app.kill(); app.wait()
    open(".config/antterm/config", "w").write(settings.replace("left", "right"))
    app = launch(); enter("stty size > ~/p12"); check("a la derecha desde el arranque, con su ancho", lambda: int((read("p12").split() or [0, 0])[1]) > 110); shot("u3-derecha")
    combo("alt", "1"); time.sleep(0.4)
    combo("ctrl+shift", "w"); time.sleep(0.6); shot("v-cerrar-fijada"); key("-k", "Return"); check("al cerrarla y confirmar se olvida", lambda: "/usr/share" not in state())
    app.kill(); app.wait()
if sys.argv[3:] == ["pestanas"]: tabs(); finish()
app = launch()
enter("echo 'ñandú €' > texto"); check("teclea texto con acentos", lambda: read("texto") == "ñandú €")
enter("tty > t1"); check("shell en un PTY", lambda: read("t1").startswith("/dev/pts/"))
enter("sleep 50; echo st=$? > st"); time.sleep(0.4); combo("ctrl", "c")
enter("echo vivo > vivo"); check("Ctrl+C interrumpe", lambda: read("vivo") == "vivo" and read("st") == "")
enter("echo a >> cuenta"); key("-k", "Up", "-k", "Return"); check("flecha arriba repite", lambda: read("cuenta") == "a\na")
say("echo mal"); combo("ctrl", "u"); enter("echo bien > linea"); check("Ctrl+U borra la línea", lambda: read("linea") == "bien")
enter("cat -v > teclas"); time.sleep(0.4); combo("ctrl+shift", "Up"); key("-k", "F7"); key("-k", "Return"); combo("ctrl", "d")
check("sin tarjetas, sus atajos llegan al programa", lambda: read("teclas") == "^[[1;6A^[[18~")
say("cat tex"); key("-k", "Tab"); enter("> tab"); check("Tab completa y no cambia el foco", lambda: read("tab") == "ñandú €")
shot("a-teclado")

enter("clear; seq 100"); time.sleep(0.4); pointer.wheel(-5); shot("a-rueda"); pointer.wheel(9)
enter("clear; echo palabra-unica otra"); time.sleep(0.4)
click(40, 63, 2); combo("ctrl+shift", "c"); say("echo "); combo("ctrl+shift", "v"); enter(" > pegado")
check("doble clic, copiar y pegar", lambda: read("pegado") == "palabra-unica")
say("echo "); click(500, 500, 1, "button2"); enter(" > medio"); check("el botón central pega la selección", lambda: read("medio") == "palabra-unica")

combo("ctrl+shift", "o"); enter("tty > t2"); check("Ctrl+Mayús+O divide", lambda: read("t2") not in ("", read("t1")))
enter("stty size > ancho1"); check("tamaño del panel", lambda: read("ancho1") != "")
cursor("set", 640, 400); cursor("press", "button1"); cursor("move", -100, 0); cursor("move", -100, 0); cursor("release", "button1"); time.sleep(0.4)
enter("stty size > ancho2"); check("el divisor se arrastra", lambda: read("ancho2") and int(read("ancho2").split()[1]) > int(read("ancho1").split()[1]) + 10)
click(100, 400); enter("tty > t3"); check("un clic cambia de panel", lambda: read("t3") == read("t1"))
combo("ctrl+alt", "Right"); enter("tty > t4"); check("Ctrl+Alt+flecha también", lambda: read("t4") == read("t2"))
click(900, 400, 1, "button3"); shot("b-menu"); key("-k", "Escape")
combo("ctrl+shift", "t"); enter("tty > t5"); check("Ctrl+Mayús+T abre pestaña", lambda: read("t5") not in ("", read("t1"), read("t2")))
combo("alt", "1"); enter("tty > t6"); check("Alt+1 vuelve", lambda: read("t6") == read("t2"))
combo("ctrl", "Tab"); combo("ctrl+shift", "w"); enter("tty > t7"); check("Ctrl+Mayús+W cierra", lambda: read("t7") == read("t2"))
combo("ctrl+shift", "f"); say("palabra"); time.sleep(0.4); shot("c-buscar"); key("-k", "Escape")
enter("echo foco > foco"); check("Escape devuelve el foco", lambda: read("foco") == "foco")

enter("vim -u NONE -i NONE -n nota"); time.sleep(0.5); say("iHola ñ"); key("-k", "Escape"); enter(":wq"); check("edita con vim", lambda: read("nota") == "Hola ñ")
enter("printf '\\033[?1000h\\033[?1006h'; head -c 9 | od -c | head -1 > raton; printf '\\033[?1000l'"); time.sleep(0.3)
click(900, 300); key("-k", "Return"); check("el ratón llega al programa", lambda: "033" in read("raton") and "<" in read("raton"))
combo("ctrl", "c")

combo("ctrl+shift", "w")
# Trackpad. Las filas miden 17 píxeles y la rejilla empieza en y = 53.
cursor("set", 600, 700)
enter("clear; seq 1000 1299"); time.sleep(0.6); check("al final no hay marca de posición", at_end)
pointer.touch(-3, -2, end=False); time.sleep(0.5); check("con los dedos apoyados la vista no vuelve", lambda: not at_end())
pointer.lift(); check("un roce vuelve al final", at_end)
enter("(sleep 1; seq 2000 2039; echo z > z1) &"); time.sleep(0.3)
pointer.touch(-5, end=False); check("llega salida", lambda: read("z1") == "z"); time.sleep(0.3); check("la salida no arrastra la vista", lambda: not at_end())
pointer.lift(); check("un roce mientras llega salida vuelve al final", at_end)
pointer.slow(*[-17] * 5); time.sleep(0.4); whole = text()
pointer.slow(-7); time.sleep(0.4); part = text(); check("una fila a medias es la misma, corrida", lambda: moved(whole, part, 7))
check("los márgenes quedan limpios", lambda: len(set(grab(8, 48, 200, 5))) == 1)
shot("h-parcial")
enter("(sleep 1; seq 3000 3199; echo z > z2) &"); time.sleep(0.3)
pointer.slow(*[-17] * 12); time.sleep(0.4); a = text(); check("llega más salida", lambda: read("z2") == "z"); time.sleep(0.3); check("lo que se lee no se mueve", lambda: same(a, text()))
pointer.slow(17, 17, 17); time.sleep(0.4); b = text(); check("bajar por la salida nueva avanza lo justo", lambda: moved(b, a, 51) and not at_end())
key("-k", "dead_acute"); check("empezar a componer vuelve al final", at_end); say("a"); combo("ctrl", "u")
enter("clear; seq 1000 1299"); time.sleep(0.6)
# Levantar los dedos y pulsar van seguidos, sin esperas: si pasan 0,2 s entre una cosa y otra, la vista ya ha vuelto.
pointer.rest(-5); pointer.lift(0); pointer.press("button1"); time.sleep(0.6); check("no vuelve con el botón pulsado", lambda: not at_end())
cursor("release", "button1"); check("al soltar, sí", at_end)
# El borde entre dos filas está en y = 393; tras el roce, 5 píxeles más abajo.
pointer.rest(-5); pointer.lift(0); pointer.set(20, 395, 0); pointer.press("button1"); pointer.release("button1"); pointer.press("button1"); pointer.button("button1", 0, 0)
wait = end_after(); check(f"tras un doble clic vuelve al final, pero espera por si viene otro ({wait:.2f} s)", lambda: 0.38 < wait < 2); cursor("set", 600, 700)
say("echo "); click(600, 700, 1, "button2"); enter(" > fila"); check("selecciona la fila que se veía", lambda: read("fila") == "1277")
enter("clear; seq 1000 1299"); time.sleep(0.6)
# Un ratón que manda píxeles y no avisa de que termina.
pointer.touch(-5, end=False, source=2); wait = end_after(); check(f"sin aviso de fin, el roce vuelve tras una espera ({wait:.2f} s)", lambda: 0.1 < wait < 2)
for _ in range(8): pointer.touch(-5, end=False, source=2); time.sleep(0.02)
time.sleep(0.5); check("y se puede subir despacio", lambda: not at_end())
pointer.touch(*[40] * 8); time.sleep(0.3); check("de vuelta al final", at_end)
for n in (1, 2):
    pointer.touch(-n, gap=0.008); time.sleep(0.8); check(f"un roce rápido de {n} px vuelve al final", lambda: at_end())
    pointer.touch(*[40] * 12); time.sleep(0.5)
enter("for i in $(seq 40); do echo $i; sleep 0.05; done; echo z > z3"); time.sleep(0.3)
for n in (1, 2): pointer.touch(-n, gap=0.008); time.sleep(0.4)
check("termina la salida", lambda: read("z3") == "z"); time.sleep(0.3); check("también mientras llega salida", at_end)
pointer.touch(*[40] * 12); time.sleep(0.5)
pointer.touch(-5, -5, gap=0.008); time.sleep(0.6); check("un gesto corto y rápido lleva inercia", lambda: not at_end())
pointer.touch(*[40] * 12); time.sleep(0.5)
pointer.touch(*[-20] * 12); time.sleep(0.05); a = text(); time.sleep(0.4); check("la inercia sigue al levantar los dedos", lambda: not same(a, text()))
time.sleep(1.5); a = text(); time.sleep(0.3); check("y se detiene sola", lambda: same(a, text()) and not at_end())
pointer.touch(*[40] * 12); check("con inercia hacia abajo se llega al final", at_end)

enter("git init -q -b main r; cd r; git config user.name Ana; git config user.email a@b.c; echo 1 > uno; git add .; git commit -qm uno; echo 2 > uno; clear")
time.sleep(2); shot("d-panel")
click(1098, 181); time.sleep(0.4); click(939, 252); time.sleep(0.8); shot("e-cambios")
staged = lambda: sp.run(["git", "-C", W + "/r", "diff", "--cached", "--name-only"], capture_output=True, text=True).stdout.strip()
check("la casilla prepara el archivo", lambda: staged() == "uno")
click(1050, 715); key("-k", "dead_acute"); click(400, 400); click(1050, 715); say("a el panel ñ "); key("-k", "dead_acute"); say("u"); combo("ctrl", "Return")
log = lambda: sp.run(["git", "-C", W + "/r", "log", "-1", "--format=%s"], capture_output=True, text=True).stdout.strip()
check("Ctrl+Intro crea el commit", lambda: log() == "a el panel ñ ú"); shot("f-commit")
click(1100, 107); time.sleep(0.4); click(1100, 153); time.sleep(0.6); say("men"); key("-k", "dead_acute"); say("u"); key("-k", "Return")
branch = lambda: sp.run(["git", "-C", W + "/r", "branch", "--show-current"], capture_output=True, text=True).stdout.strip()
check("tecla muerta en el nombre de una rama", lambda: branch() == "menú"); time.sleep(0.4)
key("-k", "Escape"); enter("echo x > vuelta"); check("Escape vuelve al terminal", lambda: read("r/vuelta") == "x")
enter("sleep 60"); time.sleep(0.4); combo("ctrl+shift", "q"); shot("g-cerrar"); check("cerrar con un proceso pide confirmación", lambda: app.poll() is None)
key("-k", "Return"); check("y al confirmar termina", lambda: app.poll() == 0)
if app.poll() is None: app.kill()

# Tarjetas: la configuración de serie. Cabecera de 23 píxeles, filas de 17 y separación de 10; la primera empieza en y = 53.
os.remove(".config/antterm/config"); app = launch(); REPEAT = 1240
def paste_to(f): say("printf %s '"); combo("ctrl+shift", "v"); enter("' > " + f)
enter("clear"); time.sleep(0.3); enter("echo x >> veces"); check("ejecuta en una tarjeta", lambda: read("veces") == "x"); time.sleep(0.3)
click(REPEAT, 65, 2); time.sleep(0.5); check("Repetir no ejecuta", lambda: read("veces") == "x")
shot("i-repetir"); key("-k", "Return"); check("Repetir escribe el comando, una vez aunque sea un doble clic", lambda: read("veces") == "x\nx")
enter("clear"); time.sleep(0.3); enter("echo uno dos"); time.sleep(0.3); enter("echo tres cuatro"); time.sleep(0.4)
cursor("set", 47, 101); cursor("press", "button1"); cursor("move", 10, 30); cursor("set", 38, 168); cursor("release", "button1"); time.sleep(0.3)
combo("ctrl+shift", "c"); shot("j-seleccion"); paste_to("sel"); check("arrastrar entre dos tarjetas copia sin cabeceras", lambda: read("sel") == "dos\necho tres cuatro\ntres")
enter("clear"); time.sleep(0.3); enter("echo uno dos"); time.sleep(0.3); enter("(echo mal; exit 3)"); time.sleep(0.4)
cursor("set", 600, 700); combo("ctrl+shift", "Up"); shot("k-seleccionada"); combo("ctrl+shift", "Up"); combo("ctrl+shift", "c"); paste_to("salida")
check("Ctrl+Mayús+↑ y Ctrl+Mayús+C copian la salida", lambda: read("salida") == "uno dos")
enter("clear"); time.sleep(0.3); enter("cat -v > esc"); time.sleep(0.4); combo("ctrl+shift", "Up")
key("-k", "Escape"); say("a"); key("-k", "Escape"); say("b"); key("-k", "Return"); combo("ctrl", "d"); check("solo llega al programa el Escape que no quita la selección", lambda: read("esc") == "a^[b")
enter("clear"); time.sleep(0.3); enter("echo menu"); time.sleep(0.4); click(100, 101, 1, "button3"); shot("l-menu")
click(170, 195); time.sleep(0.4); paste_to("orden"); check("el menú de la tarjeta copia el comando", lambda: read("orden") == "echo menu")
enter("clear"); time.sleep(0.3); enter("printf 'parte\\n\\e]133;L;k=%s\\a' \"$_ant_key\""); time.sleep(0.4)
click(100, 85, 1, "button3"); time.sleep(0.3); cursor("set", 160, 205); cursor("set", 170, 208); time.sleep(1); shot("m-menu-incompleta")
click(170, 208); key("-k", "Escape"); time.sleep(0.3); paste_to("nada"); check("sin la salida entera, el menú no la copia", lambda: read("nada") == "echo menu")
enter("vim -u NONE -i NONE -n otra"); time.sleep(0.5); say("iHola"); key("-k", "Escape"); enter(":wq"); check("vim también con tarjetas", lambda: read("otra") == "Hola")
enter("printf '\\033[?1049h'; cat -v > teclas2; printf '\\033[?1049l'"); time.sleep(0.4); combo("ctrl+shift", "Up"); combo("ctrl+shift", "Down"); key("-k", "Return"); combo("ctrl", "d")
check("en la pantalla alternativa también", lambda: read("teclas2") == "^[[1;6A^[[1;6B")
enter("clear; seq 1000 1299"); time.sleep(0.6); cursor("set", 600, 700); pointer.touch(*[-20] * 12); time.sleep(1.5); check("el trackpad desplaza las tarjetas", lambda: not at_end()); shot("n-lejos")
key("-k", "dead_acute"); check("empezar a componer vuelve al final, con tarjetas", at_end); key("-k", "Escape"); pointer.touch(*[-20] * 12); time.sleep(1.5)
pointer.touch(*[40] * 16); time.sleep(0.3); check("y vuelve al final", at_end)
# Lo de siempre, dentro de una tarjeta.
pointer.wheel(-2); time.sleep(0.4); a = text(); pointer.wheel(-1); time.sleep(0.4); check("un paso de la rueda sube tres filas", lambda: moved(a, text(), 51))
pointer.wheel(9); check("y la rueda vuelve al final", at_end)
enter("clear"); time.sleep(0.3); enter("echo palabra-suelta otra"); time.sleep(0.4)
click(40, 101, 2); time.sleep(0.4); say("echo "); click(500, 500, 1, "button2"); enter(" > medio2"); check("el botón central pega lo seleccionado en una tarjeta", lambda: read("medio2") == "palabra-suelta")
say("echo "); key("-k", "dead_acute"); say("a"); enter(" > muerta"); check("tecla muerta", lambda: read("muerta") == "á")
def composed(name, want, *steps):
    """Lo que recibe un programa: cada paso es una tecla con nombre, un texto o algo que hacer."""
    f = f"compuesto{composed.n}"; composed.n += 1; enter(f"cat > {f}"); time.sleep(0.3)
    for s in steps: s() if callable(s) else say(s) if len(s) == 1 else key("-k", s)
    key("-k", "Return"); combo("ctrl", "d"); check(name, lambda: read(f) == want)
composed.n = 0
composed("tecla muerta y espacio", "'", "dead_acute", " ")
composed("dos teclas muertas iguales", "´", "dead_acute", "dead_acute")
composed("dos teclas muertas distintas", "ǘ", "dead_acute", "dead_diaeresis", "u")
composed("Compose", "©", "Multi_key", "o", "c")
composed("Escape cancela la composición", "ea", "e", "dead_acute", "Escape", "a")
composed("Retroceso también, sin borrar lo escrito", "ea", "e", "dead_acute", "BackSpace", "a")
composed("lo que no combina no se pierde", "x\u0301", "dead_acute", "x")
composed("al volver el foco se sigue componiendo", "á", "dead_acute", lambda: combo("ctrl+shift", "f"), "Escape", "a")
composed("cerrar un panel a medio componer no afecta a otro", "a", lambda: combo("ctrl+shift", "o"), lambda: time.sleep(1), "dead_acute", lambda: combo("ctrl+shift", "w"), "a")
composed("componer quita la selección de la tarjeta", "á\x1bb", lambda: combo("ctrl+shift", "Up"), "dead_acute", "a", "Escape", "b")
def field(name, want, *steps):
    """Lo que queda en el buscador, un campo de texto de GTK."""
    f = f"campo{field.n}"; field.n += 1; combo("ctrl+shift", "f"); time.sleep(0.2)
    for s in steps: s() if callable(s) else say(s) if len(s) == 1 else key("-k", s)
    combo("ctrl", "a"); combo("ctrl", "c"); key("-k", "Escape"); time.sleep(0.2); paste_to(f); check(name, lambda: read(f) == want)
field.n = 0
field("buscador: tecla muerta entre letras", "múa", "m", "dead_acute", "u", "a")
field("buscador: lo compuesto sustituye a lo seleccionado", "ú", "a", "b", lambda: combo("ctrl", "a"), "dead_acute", "u")
field("buscador: dos teclas muertas", "ǘ", "dead_acute", "dead_diaeresis", "u")
field("buscador: Compose", "©", "Multi_key", "o", "c")
field("buscador: Escape cancela la composición y no lo cierra", "ea", "e", "dead_acute", "Escape", "a")
field("buscador: Retroceso también, sin borrar lo escrito", "ea", "e", "dead_acute", "BackSpace", "a")
field("buscador: lo que no combina no se pierde", "x\u0301", "dead_acute", "x")
field("buscador: Retroceso y flechas, como siempre", "abc", "a", "c", "x", "BackSpace", "Left", "b")
# sway solo avisa a la app de que hay un método de entrada cuando su ventana recibe el foco: se lo quita y se lo devuelve otra.
method = InputMethod(); combo("ctrl+shift", "n"); time.sleep(1.5); combo("ctrl", "d"); time.sleep(0.7); check("el método de entrada atiende a la terminal", lambda: method.serial > 0)
composed("con un método de entrada que no toma las teclas, igual", "á", "dead_acute", "a")
field("buscador: con un método de entrada, cada tecla una sola vez", "á", method.grab, "dead_acute", "a", method.release)
composed("con un método de entrada, cada tecla una sola vez", "á", method.grab, "dead_acute", "a", method.stop); check("y pasaron por él", lambda: method.seen == ["dead_acute", "a"] * 2)
enter("clear"); time.sleep(0.3); enter("echo https://ejemplo.test/uno"); time.sleep(0.4)
held = sp.Popen(["wtype", "-M", "ctrl", "-s", "900", "-m", "ctrl"]); time.sleep(0.4); click(60, 101); held.wait()
check("Ctrl+clic abre un enlace de una tarjeta", lambda: read("abierto") == "https://ejemplo.test/uno")
enter("clear"); time.sleep(0.3); enter("seq 5; printf '\\033[?1000h\\033[?1006h'; head -c 9 > raton2; printf '\\033[?1000l'"); time.sleep(0.4)
click(26, 135); key("-k", "Return"); check("un programa recibe el ratón en la celda que se ve", lambda: read("raton2") == "[<0;3;4M"); combo("ctrl", "c")
enter("clear"); time.sleep(0.3); enter("echo botones"); time.sleep(0.4); cursor("set", 300, 101); time.sleep(0.3)
def hidden(): return len({r[i:i + 3] for r in grab(900, 57, 360, 14) for i in range(0, len(r), 3)}) == 1
check("los botones se ven bajo el ratón", lambda: not hidden()); say("x"); check("escribir los oculta", hidden)
cursor("move", 5, 0); time.sleep(0.3); key("-k", "dead_acute"); check("componer también", hidden); key("-k", "Escape")
cursor("move", 5, 0); check("mover el ratón los enseña otra vez", lambda: not hidden()); combo("ctrl", "u")
combo("ctrl", "d"); check("salir del shell cierra la ventana", lambda: app.poll() == 0)
if app.poll() is None: app.kill()

# Los campos del panel, con un `gh` de mentira que no encuentra ninguna PR: nada sale a la red.
os.makedirs("bin"); open("bin/gh", "w").write("#!/bin/sh\necho no pull requests found >&2; exit 1\n"); os.chmod("bin/gh", 0o755)
sp.run("""git init -q -b main pr; cd pr; git config user.name Ana; git config user.email a@b.c; git remote add origin https://github.com/ana/pr.git
git commit -q --allow-empty -m uno; git switch -qc rama; git commit -q --allow-empty -m dos""", shell=True, check=True)
TITLE, BODY, MESSAGE = (1100, 378), (1100, 470), (1050, 720)
def written(name, at, want, *steps):
    """Lo que queda en un campo del panel que antes estaba vacío."""
    f = f"panel{written.n}"; written.n += 1; click(*at); combo("ctrl", "a"); key("-k", "BackSpace")
    for s in steps: s() if callable(s) else say(s) if len(s) == 1 else key("-k", s)
    combo("ctrl", "a"); combo("ctrl", "c"); key("-k", "BackSpace"); click(400, 500); paste_to(f"~/{f}"); check(name, lambda: read(f) == want)
written.n = 0
def panel(tab, **env):
    app = launch(PATH=f"{W}/bin:" + os.environ["PATH"], **env); enter("cd pr; clear"); time.sleep(2.5); click(tab, 294); time.sleep(0.8); return app
app = panel(1211); shot("o-pr")
written("título de la PR: tecla muerta", TITLE, "múa", "m", "dead_acute", "u", "a")
written("descripción de la PR: tecla muerta", BODY, "múa", "m", "dead_acute", "u", "a")
written("descripción de la PR: lo compuesto sustituye a lo seleccionado", BODY, "ú", "a", "b", lambda: combo("ctrl", "a"), "dead_acute", "u")
method = InputMethod(); combo("ctrl+shift", "n"); time.sleep(1.5); combo("ctrl", "d"); time.sleep(0.7)
written("descripción de la PR: con un método de entrada, cada tecla una sola vez", BODY, "á", method.grab, "dead_acute", "a", method.release)
check("y pasaron por él, también ahí", lambda: method.seen == ["dead_acute", "a"]); method.stop(); app.kill(); app.wait()
# Un método de entrada que compone dentro de GTK recibe la tecla antes que nosotros: enseña el acento a medias.
app = panel(1098, GTK_IM_MODULE="gtk-im-context-simple")
def reach():
    """Columna más a la derecha con algo escrito en el mensaje del commit; varias veces, por el parpadeo del cursor."""
    rows = [r for _ in range(8) if not time.sleep(0.1) for r in grab(934, 684, 200, 16)]
    return max(i for r in rows for i in range(0, len(r), 3) if r[i:i + 3] != r[-3:]) // 3
click(*MESSAGE); say("mm"); before = reach(); key("-k", "dead_acute"); after = reach(); shot("p-a-medias")
check("mensaje del commit: el método de entrada del sistema va primero", lambda: after > before + 2)
written("y se compone una sola vez", MESSAGE, "á", "dead_acute", "a"); app.kill(); app.wait()
finish()
