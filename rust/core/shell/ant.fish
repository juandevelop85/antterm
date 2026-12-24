# Marcas de antTerm para sus tarjetas de comandos. Se carga con `fish --init-command`, después de config.fish.
# Sin probar: el motor no lo usa todavía.

set -g _ant_key $ANTTERM_KEY
set -e ANTTERM_KEY
set -g _ant_ran 0
set -g _ant_shown 0

# Marca $argv[1] con los campos $argv[2]. La salida del shell puede estar redirigida.
function _ant_mark
    if isatty stdout
        printf '\e]133;%s;k=%s%s\a' $argv[1] $_ant_key "$argv[2]"
    else
        printf '\e]133;%s;k=%s%s\a' $argv[1] $_ant_key "$argv[2]" >/dev/tty 2>/dev/null
    end
end

function _ant_preexec --on-event fish_preexec
    set -g _ant_ran 1
    # El motor descarta las marcas de más de 1 MiB.
    set -l command (string escape --style=url -- "$argv[1]" | string join '%0A')
    if test -n "$command" -a (string length -- "$command") -lt 1000000
        _ant_mark C ";url=$command"
    else
        _ant_mark C
    end
end

function _ant_postexec --on-event fish_postexec
    set -l ant_status $status
    test $_ant_ran = 1; and _ant_mark D ";e=$ant_status"
    set -g _ant_ran 0
    set -g _ant_shown 0
end

# Antes de cada prompt: si el anterior acabó sin ejecutar nada, lo avisa. Vuelve a envolver fish_prompt si alguien lo cambió.
function _ant_prompt --on-event fish_prompt
    test $_ant_shown = 1; and _ant_mark D
    set -g _ant_shown 1
    printf '\e]7;file://%s\a' (string escape --style=url -- $PWD | string collect)
    _ant_wrap
end

function _ant_wrap
    if not functions -q fish_prompt; or string match -q '*_ant_user_prompt*' -- (functions fish_prompt | string collect)
        return
    end
    functions -e _ant_user_prompt
    functions -c fish_prompt _ant_user_prompt
    function fish_prompt
        # El prompt del usuario puede leer el código del último comando.
        set -l ant_status $status
        printf '\e]133;A;k=%s\a' $_ant_key
        _ant_return $ant_status
        _ant_user_prompt
        printf '\e]133;B;k=%s\a' $_ant_key
    end
end

function _ant_return
    return $argv[1]
end

if test -n "$_ant_key"
    _ant_wrap
end
