# Marcas de antTerm para sus tarjetas de comandos. Se carga con `fish --init-command`, después de config.fish.
# $argv[1]: archivo con la clave. En el entorno la heredarían los programas que arranque config.fish.
# `builtin` evita las funciones y los alias del usuario; `string`, `set` o `test` no se pueden redefinir en fish.

set -g _ant_key (string collect <$argv[1])
command rm -f $argv[1]
# Solo se ha probado con fish 4: con los anteriores, vista clásica.
string match -qr '^([4-9]|\d\d)' -- $version; or set _ant_key
set -g _ant_state
set -g _ant_a (builtin printf '\e]133;A;k=%s\a' $_ant_key)
set -g _ant_b (builtin printf '\e]133;B;k=%s\a' $_ant_key)

# Marca $argv[1] con los campos $argv[2]. La salida del shell puede estar redirigida.
function _ant_mark
    if test -t 1
        builtin printf '\e]133;%s;k=%s%s\a' $argv[1] $_ant_key "$argv[2]"
    else
        builtin printf '\e]133;%s;k=%s%s\a' $argv[1] $_ant_key "$argv[2]" >/dev/tty 2>/dev/null
    end
end

# Antes de cada prompt: si el anterior acabó sin ejecutar nada, lo avisa. `l=1`: fish ya deja el prompt en una fila nueva.
function _ant_prompt --on-event fish_prompt
    test "$_ant_state" = shown; and _ant_mark D ';l=1'
    set _ant_state shown
    builtin printf '\e]7;file://%s\a' (string escape --style=url -- $PWD)
    _ant_wrap
end

function _ant_preexec --on-event fish_preexec
    # Alguien cambió el prompt después de marcarlo: salió sin marcas.
    if not _ant_wrapped
        _ant_unwrap
        set _ant_state
        _ant_mark L
        return
    end
    _ant_unwrap
    # Una línea en blanco no es un comando.
    string match -qr '\S' -- "$argv[1]"; or return
    set _ant_state running
    # El motor descarta las marcas de más de 1 MiB.
    set -l url (string escape --style=url -- "$argv[1]")
    if test -n "$url" -a (string length -- "$url") -lt 1000000
        _ant_mark C ";url=$url"
    else
        _ant_mark C
    end
end

function _ant_postexec --on-event fish_postexec
    set -l code $status
    test "$_ant_state" = running; and _ant_mark D ";l=1;e=$code"
    set _ant_state
end

# `read` lee como el prompt, pero el comando sigue en marcha.
function _ant_read --on-event fish_read
    test "$_ant_state" = running; and _ant_mark R
end

function _ant_wrapped
    builtin functions fish_prompt | string match -q '*_ant_user_prompt*'
end

# El prompt solo está cambiado mientras se escribe. Así, lo que ejecute el usuario (`funcsave fish_prompt`, el `activate`
# de un entorno de Python) encuentra el suyo.
function _ant_wrap
    _ant_unwrap
    builtin functions -q fish_prompt; or return
    builtin functions -c fish_prompt _ant_user_prompt
    function fish_prompt
        # Lo primero, para que vea $status y $pipestatus. Como fish, no cuenta el último salto de línea.
        set -l ant_lines (_ant_user_prompt)
        set -q ant_lines[1]; or set ant_lines ''
        set ant_lines[-1] $ant_lines[-1]$_ant_b
        string join \n -- $ant_lines
    end
    # El modo de edición se escribe delante del prompt.
    builtin functions -q fish_mode_prompt; and builtin functions -c fish_mode_prompt _ant_user_mode
    function fish_mode_prompt
        builtin printf %s $_ant_a
        builtin functions -q _ant_user_mode; and _ant_user_mode
    end
end

function _ant_unwrap
    if builtin functions -q _ant_user_prompt
        if _ant_wrapped
            builtin functions -e fish_prompt
            builtin functions -c _ant_user_prompt fish_prompt
        end
        builtin functions -e _ant_user_prompt
    end
    if builtin functions fish_mode_prompt | string match -q '*_ant_user_mode*'
        builtin functions -e fish_mode_prompt
        builtin functions -q _ant_user_mode; and builtin functions -c _ant_user_mode fish_mode_prompt
    end
    builtin functions -e _ant_user_mode
end

if test -z "$_ant_key"
    builtin functions -e _ant_prompt _ant_preexec _ant_postexec _ant_read
end
