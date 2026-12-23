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
    def frame(self): self.send(5, 4, b""); time.sleep(0.04)
    def set(self, x, y): self.at = (x, y); self.send(5, 1, struct.pack("=IIIII", self.now(), x, y, 1280, 800)); self.frame()
    def move(self, dx, dy): self.set(self.at[0] + dx, self.at[1] + dy)
    def button(self, b, down): self.send(5, 2, struct.pack("=III", self.now(), {"button1": 272, "button3": 273, "button2": 274}[b], down)); self.frame()
    def press(self, b): self.button(b, 1)
    def release(self, b): self.button(b, 0)
    def wheel(self, n): self.send(5, 5, struct.pack("=I", 0)); self.send(5, 7, struct.pack("=IIii", self.now(), 0, n * 15 * 256, n)); self.frame()
def cursor(what, *a): getattr(pointer, what)(*a)
def click(x, y, n=1, b="button1"):
    cursor("set", x, y)
    for _ in range(n): cursor("press", b); cursor("release", b)
    time.sleep(0.25)
def shot(n): time.sleep(0.3); sp.run(["grim", f"{out}/{n}.png"], check=True)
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
