# Marcas de antTerm para sus tarjetas de comandos. Se carga con `fish --init-command`, después de config.fish.
# $argv[1]: archivo con la clave. En el entorno la heredarían los programas que arranque config.fish.
# No cambia ninguna función del usuario: dónde empieza el prompt lo dice la marca `A` que fish 4 envía por su cuenta, y el
# motor solo la acepta entre nuestros avisos `P` y `C`.
# `builtin` evita las funciones y los alias del usuario; `string`, `set` o `test` no se pueden redefinir en fish.

# Sin el archivo, o con un fish anterior al 4, no hace nada: vista clásica.
if test -r "$argv[1]"; and string match -qr '^([4-9]|\d\d)' -- "$version"
    builtin read -g _ant_key <$argv[1]
    command rm -f $argv[1] 2>/dev/null
    set -g _ant_running

    # Marca $argv[1] con los campos $argv[2]. La salida del shell puede estar redirigida.
    function _ant_mark
        if test -t 1
            builtin printf '\e]133;%s;k=%s%s\a' $argv[1] $_ant_key "$argv[2]"
        else
            builtin printf '\e]133;%s;k=%s%s\a' $argv[1] $_ant_key "$argv[2]" >/dev/tty 2>/dev/null
        end
    end

    # Antes de cada prompt.
    function _ant_prompt --on-event fish_prompt
        builtin printf '\e]7;file://%s\a' (string escape --style=url -- $PWD)
        if string length -q -- (builtin commandline)
            _ant_mark P ';w=1'
        else
            _ant_mark P
        end
    end

    function _ant_preexec --on-event fish_preexec
        # Una línea en blanco no es un comando.
        string match -qr '\S' -- "$argv[1]"; or return
        set _ant_running 1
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
        set -q _ant_running[1]; and _ant_mark D ";l=1;e=$code"
        set _ant_running
    end

    # `read` lee como el prompt, pero el comando sigue en marcha.
    function _ant_read --on-event fish_read
        set -q _ant_running[1]; and _ant_mark R
    end
else if test -n "$argv[1]"
    # Un fish anterior al 4 tampoco deja la clave por ahí.
    command rm -f $argv[1] 2>/dev/null
end
