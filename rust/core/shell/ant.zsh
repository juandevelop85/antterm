# Marcas de antTerm para sus tarjetas de comandos. antTerm lo pone como .zshenv de un ZDOTDIR propio.
# Todo se define antes de leer los archivos del usuario, para que sus alias y opciones no lo cambien.

if [[ -n ${ANTTERM_ZDOTDIR+x} ]]; then
  export ZDOTDIR=$ANTTERM_ZDOTDIR
else
  unset ZDOTDIR
fi
typeset -g _ant_key=${ANTTERM_KEY-}
unset ANTTERM_KEY ANTTERM_ZDOTDIR

# La salida del shell puede estar redirigida.
_ant_write() {
  if [[ -t 1 ]]; then
    builtin print -rn -- "$1"
  else
    { builtin print -rn -- "$1" >/dev/tty } 2>/dev/null
  fi
  builtin return 0
}
# Marca $1 con los campos $2.
_ant_mark() {
  _ant_write $'\e]133;'"$1;k=$_ant_key$2"$'\a'
}

# Deja el prompt del usuario sin marcas: los programas lo heredan si está exportado.
_ant_unwrap() {
  if [[ $PS1 == *"$_ant_a"* ]]; then PS1=${PS1//"$_ant_a"/}; fi
  if [[ $PS1 == *"$_ant_b"* ]]; then PS1=${PS1//"$_ant_b"/}; fi
}

# Fin del comando, con su código $1. Si $2, zsh ya escribió PROMPT_EOL_MARK tras una salida sin salto final: se dice cómo es
# para no copiarla con la salida.
_ant_done() {
  builtin emulate -L zsh -o extended_glob -o no_multibyte
  builtin local mark= MATCH MBEGIN MEND
  if (( $2 )); then
    mark=${PROMPT_EOL_MARK-'%B%S%#%s%b'}
    mark=${(%)mark}
    mark=${${mark//\%/%25}//;/%3B}
    mark=";m="${mark//(#m)[$'\x01'-$'\x1f'$'\x7f']/%${(l:2::0:)$(([##16]#MATCH))}}
  fi
  _ant_mark D ";e=$1$mark"
}

# Quita todo lo nuestro: vista clásica. Es para las trampas DEBUG del usuario, que saltarían con cada línea.
_ant_leave() {
  # La trampa vuelve al salir de aquí.
  { builtin emulate -L zsh -o no_xtrace -o no_all_export; builtin trap - DEBUG } 2>/dev/null
  _ant_unwrap
  # Una C sin B le dice al motor que no espere más tarjetas.
  if [[ $_ant_state == running ]]; then
    _ant_done $1 0
    _ant_mark C
  fi
  precmd_functions=(${precmd_functions:#_ant_*})
  preexec_functions=(${preexec_functions:#_ant_*})
  if [[ $functions[precmd] == $_ant_own ]]; then builtin unfunction precmd; fi
  builtin unfunction -m '_ant_*'
  builtin unset -m '_ant_*'
  # Puede seguir dentro del `precmd` del usuario.
  if (( $+functions[precmd] )); then _ant_first() { builtin return $? }; fi
}

# Primero de precmd_functions: el comando terminó, o el prompt acabó sin ejecutar nada.
_ant_precmd() {
  {
    builtin local ant_status=$? eol=0
    # Un comando pudo poner la trampa. Mirarlo cuesta un subshell: no se hace en cada Intro vacío.
    if [[ $_ant_state != shown ]]; then
      case "$(builtin trap)" in
        (*"trap -- "*" DEBUG"*|*"TRAPDEBUG ()"*) _ant_leave $ant_status; builtin return 0 ;;
      esac
    fi
    if [[ -o prompt_sp && -o prompt_cr ]]; then eol=1; fi
    builtin emulate -L zsh -o no_xtrace -o no_all_export
  } 2>/dev/null
  # Dentro de un widget (los de fzf llaman a los precmd) el prompt sigue siendo el mismo.
  if (( ! ${+WIDGET} )); then
    case $_ant_state in
      running) _ant_done $ant_status $eol ;;
      ?*) _ant_mark D ;;
    esac
    _ant_state=
  fi
  _ant_unwrap
  builtin return 0
}

# Último de precmd_functions, porque algunos temas rehacen el prompt en cada precmd.
_ant_prompt() {
  {
    builtin local ant_status=$? percent=0 eol=0
    if [[ -o prompt_sp && -o prompt_cr ]]; then eol=1; fi
    if [[ -o prompt_percent ]]; then percent=1; fi
    builtin emulate -L zsh -o no_xtrace -o no_all_export -o extended_glob -o no_multibyte
  } 2>/dev/null
  # Si alguien quitó _ant_precmd de la lista, falta su parte.
  if [[ $_ant_state == running ]]; then _ant_done $ant_status $eol; fi
  _ant_unwrap
  _ant_state=shown
  # Lo que venga detrás aún puede cambiar este prompt.
  if [[ $precmd_functions[-1] != _ant_prompt ]]; then _ant_state=unsure; fi
  _ant_order
  if [[ $percent == 0 || ${(t)PS1} == *readonly* ]]; then
    _ant_state=
    builtin return 0
  fi
  builtin local dir=${PWD//\%/%25} MATCH MBEGIN MEND
  dir=${dir//(#m)[$'\x01'-$'\x1f'$'\x7f']/%${(l:2::0:)$(([##16]#MATCH))}}
  _ant_write $'\e]7;file://'$dir$'\a'
  # Un % suelto al final se comería el principio de la marca.
  if [[ $PS1 == (|*[^%])(%%)#% ]]; then PS1+=%; fi
  PS1=$_ant_a$PS1$_ant_b
  builtin return 0
}

# Pone lo nuestro en su sitio si otros cambiaron las listas.
_ant_order() {
  builtin emulate -L zsh -o no_all_export
  if [[ $precmd_functions[1] != _ant_precmd || $precmd_functions[-1] != _ant_prompt ]]; then
    precmd_functions=(_ant_precmd ${precmd_functions:#(_ant_precmd|_ant_prompt)} _ant_prompt)
  fi
  if (( ! ${preexec_functions[(Ie)_ant_preexec]} )); then preexec_functions=(_ant_preexec $preexec_functions); fi
}

_ant_preexec() {
  { builtin emulate -L zsh -o no_xtrace -o no_all_export } 2>/dev/null
  if [[ $_ant_state == unsure && $PS1 != *"$_ant_b"* ]]; then _ant_state=; fi
  _ant_unwrap
  if [[ -n $_ant_state ]]; then
    _ant_state=running
    # Vacío si zsh no sabe qué se escribió. El motor descarta las marcas de más de 1 MiB.
    if [[ -n $1 ]] && (( ${#1} < 100000 )); then
      _ant_mark C ";cmd=${(q)1}"
    else
      _ant_mark C
    fi
  fi
  builtin return 0
}

# Cuerpo del `precmd` provisional. El usuario pudo guardarlo dentro del suyo: entonces no se borra, y conserva $?.
_ant_first() {
  builtin local ant_status=$?
  case "$(builtin trap)" in
    (*"trap -- "*" DEBUG"*|*"TRAPDEBUG ()"*) _ant_leave $ant_status; builtin return $ant_status ;;
  esac
  builtin emulate -L zsh -o no_xtrace -o no_all_export
  _ant_order
  if [[ $functions[precmd] == $_ant_own ]]; then
    builtin unfunction precmd
    ant_status=0
  fi
  builtin return $ant_status
}

typeset -g _ant_state=
typeset -g _ant_a=$'%{\e]133;A;k='$_ant_key$'\a%}' _ant_b=$'%{\e]133;B;k='$_ant_key$'\a%}'
typeset -ga precmd_functions preexec_functions
if [[ -o interactive && -n $_ant_key ]]; then
  _ant_order
  # zsh llama a `precmd` antes de mirar precmd_functions: en el primer prompt, con los archivos del usuario ya leídos,
  # se ordena la lista y esta función desaparece. Si el usuario define la suya, vale la suya.
  precmd() { { _ant_first } 2>/dev/null }
  typeset -g _ant_own=$functions[precmd]
fi

if [[ -r ${ZDOTDIR-$HOME}/.zshenv ]]; then
  source ${ZDOTDIR-$HOME}/.zshenv
fi
