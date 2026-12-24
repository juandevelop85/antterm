#!/usr/bin/env python3
"""Prueba con teclado y ratón reales en el escritorio virtual: linux/desktop.sh linux/input-test.py BINARIO CARPETA"""
import os, socket, struct, subprocess as sp, sys, time
binary, out = sys.argv[1:3]
os.makedirs(out, exist_ok=True)
os.chdir(os.environ["HOME"])
W = os.environ["HOME"]
open(".bash_profile", "w").write("PS1='$ '; echo si > listo\n")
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
class Pointer:
    """Cliente Wayland mínimo que crea un ratón virtual (zwlr_virtual_pointer_v1)."""
    def __init__(self):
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
        iface = b"zwlr_virtual_pointer_manager_v1\0"
        self.send(2, 0, struct.pack("=II", names[iface[:-1].decode()], len(iface)) + iface + struct.pack("=II", 1, 4))
        self.send(4, 0, struct.pack("=II", 0, 5)); self.at = (0, 0)
    def send(self, obj, op, body): self.s.sendall(struct.pack("=II", obj, (len(body) + 8) << 16 | op) + body)
    def now(self): return int(time.time() * 1000) & 0xFFFFFFFF
    def frame(self, gap=0.04): self.send(5, 4, b""); time.sleep(gap)
    def set(self, x, y): self.at = (x, y); self.send(5, 1, struct.pack("=IIIII", self.now(), x, y, 1280, 800)); self.frame()
    def move(self, dx, dy): self.set(self.at[0] + dx, self.at[1] + dy)
    def button(self, b, down): self.send(5, 2, struct.pack("=III", self.now(), {"button1": 272, "button3": 273, "button2": 274}[b], down)); self.frame()
    def press(self, b): self.button(b, 1)
    def release(self, b): self.button(b, 0)
    def wheel(self, n): self.send(5, 5, struct.pack("=I", 0)); self.send(5, 7, struct.pack("=IIii", self.now(), 0, n * 15 * 256, n)); self.frame()
    def touch(self, *steps, end=True, source=1, gap=0.04):
        """Dedos sobre el trackpad: cada paso, en píxeles (> 0, hacia abajo). Al final se levantan."""
        for d in steps: self.send(5, 5, struct.pack("=I", source)); self.send(5, 3, struct.pack("=IIi", self.now(), 0, int(d * 256))); self.frame(gap)
        if end: self.lift()
    def slow(self, *steps):
        """Con los dedos quietos antes de levantarlos: sin inercia."""
        self.touch(*steps, end=False); time.sleep(0.3); self.lift()
    def lift(self): self.send(5, 5, struct.pack("=I", 1)); self.send(5, 6, struct.pack("=II", self.now(), 0)); self.frame()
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
    try: return open(os.path.join(W, f)).read().strip()
    except OSError: return ""
def check(name, f):
    global bad
    end = time.time() + 5
    while not (ok := f()) and time.time() < end: time.sleep(0.05)
    print("✓" if ok else "✗", name, flush=True); bad += not ok

# Un teclado siempre conectado: al aparecer uno nuevo se perdería la primera tecla de cada orden.
keyboard = sp.Popen(["wtype", "-s", "600000"]); pointer = Pointer(); pointer.set(600, 700); time.sleep(0.3)
app = sp.Popen([binary, "-d", W], stderr=open(W + "/app.log", "w"))

end = time.time() + 20  # el shell avisa cuando arranca; antes se perderían las teclas
while read("listo") != "si" and time.time() < end: time.sleep(0.05)
time.sleep(1)
# sway no da el foco a un teclado virtual hasta que pulsa algo, y esas primeras teclas se pierden:
# se repite una orden hasta que llega. Desde ahí, cualquier tecla perdida cuenta como fallo.
end = time.time() + 15
while read("arranque") != "si" and time.time() < end: combo("ctrl", "u"); enter("echo si > arranque"); time.sleep(0.3)
enter("echo 'ñandú €' > texto"); check("teclea texto con acentos", lambda: read("texto") == "ñandú €")
enter("tty > t1"); check("shell en un PTY", lambda: read("t1").startswith("/dev/pts/"))
enter("sleep 50; echo st=$? > st"); time.sleep(0.4); combo("ctrl", "c")
enter("echo vivo > vivo"); check("Ctrl+C interrumpe", lambda: read("vivo") == "vivo" and read("st") == "")
enter("echo a >> cuenta"); key("-k", "Up", "-k", "Return"); check("flecha arriba repite", lambda: read("cuenta") == "a\na")
say("echo mal"); combo("ctrl", "u"); enter("echo bien > linea"); check("Ctrl+U borra la línea", lambda: read("linea") == "bien")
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
pointer.slow(-5); cursor("press", "button1"); time.sleep(0.6); check("no vuelve con el botón pulsado", lambda: not at_end())
cursor("release", "button1"); check("al soltar, sí", at_end)
# El borde entre dos filas está en y = 393; tras el roce, 5 píxeles más abajo.
pointer.slow(-5); cursor("set", 20, 395); cursor("press", "button1"); cursor("release", "button1"); cursor("press", "button1"); pointer.send(5, 2, struct.pack("=III", pointer.now(), 272, 0)); pointer.send(5, 4, b"")
wait = end_after(); check(f"tras un doble clic vuelve al final, pero espera por si viene otro ({wait:.2f} s)", lambda: 0.38 < wait < 2); cursor("set", 600, 700)
say("echo "); click(600, 700, 1, "button2"); enter(" > fila"); check("selecciona la fila que se veía", lambda: read("fila") == "1277")
enter("clear; seq 1000 1299"); time.sleep(0.6)
# Un ratón que manda píxeles y no avisa de que termina.
pointer.touch(-5, end=False, source=2); wait = end_after(); check(f"sin aviso de fin, el roce vuelve tras una espera ({wait:.2f} s)", lambda: 0.1 < wait < 2)
for _ in range(8): pointer.touch(-5, end=False, source=2); time.sleep(0.08)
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
click(1050, 715); say("Desde el panel ñ"); combo("ctrl", "Return")
log = lambda: sp.run(["git", "-C", W + "/r", "log", "-1", "--format=%s"], capture_output=True, text=True).stdout.strip()
check("Ctrl+Intro crea el commit", lambda: log() == "Desde el panel ñ"); shot("f-commit")
key("-k", "Escape"); enter("echo x > vuelta"); check("Escape vuelve al terminal", lambda: read("r/vuelta") == "x")
enter("sleep 60"); time.sleep(0.4); combo("ctrl+shift", "q"); shot("g-cerrar"); check("cerrar con un proceso pide confirmación", lambda: app.poll() is None)
key("-k", "Return"); check("y al confirmar termina", lambda: app.poll() == 0)
if app.poll() is None: app.kill()
keyboard.kill()
print(open(W + "/app.log").read()[-1500:]); print("fallos:", bad); sys.exit(bad > 0)
