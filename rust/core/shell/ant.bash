# Marcas de antTerm para sus tarjetas de comandos. antTerm arranca `-bash --posix` con ENV apuntando aquí.
# Todo se define antes de leer los archivos del usuario, para que sus alias no lo cambien.

if [ "${ANTTERM_ENV+x}" ]; then export ENV=$ANTTERM_ENV; else unset ENV; fi
_ant_key=${ANTTERM_KEY-}
unset ANTTERM_KEY ANTTERM_ENV
# Vuelve al modo normal y borra POSIXLY_CORRECT. inherit_errexit se queda puesto.
set +o posix
shopt -u inherit_errexit 2>/dev/null
# El modo POSIX usa otro historial, salvo que HISTFILE venga del entorno.
case $(declare -p HISTFILE 2>/dev/null) in
  "declare -x"*) ;;
  *) HISTFILE=$HOME/.bash_history ;;
esac

# Lo normal en bash es añadir funciones a PROMPT_COMMAND, pero una trampa DEBUG del usuario las vería. Por eso:
# - El prompt lleva dentro todo lo que envía las marcas, y se expande sin pasar por la trampa.
# - PROMPT_COMMAND solo sirve para volver a marcar el prompt cuando un tema lo rehace. Nuestra orden es un bucle que no
#   da ninguna vuelta, y así no se ve, si hay una trampa DEBUG.
# - Esa orden va detrás de lo del usuario, sin cambiar si es texto o lista: lo que él lea, añada o sustituya funciona igual.
# Las funciones se saltan las opciones, los alias y las funciones del usuario; `local -` deshace los cambios al salir.

# Principio del prompt: fin del comando, carpeta y marca A. La llama PS1 en un subshell y conserva $?.
_ant_begin() {
  local s=$? dir=${PWD//\%/%25} c i out late=
  builtin set +xeauE
  c=${PROMPT_COMMAND[*]-}
  if [[ ${c//"$_ant_final"/} == *[![:space:]\;]* ]]; then late=';l=1'; fi
  builtin printf '\001'
  _ant_end "$s"
  # Readline escribe antes el modo de edición: no es salida del comando sin salto final.
  if [[ $_ant_ran$_ant_shown$late == *1* && $(builtin bind -v) == *'show-mode-in-prompt on'* ]]; then
    builtin printf '\e]133;N;k=%s\a' "$_ant_key"
    late=
  fi
  if [[ $dir == *[[:cntrl:]]* ]]; then
    LC_ALL=C out=
    for ((i = 0; i < ${#dir}; i++)); do
      c=${dir:i:1}
      if [[ $c == [[:cntrl:]] ]]; then builtin printf -v c '%%%02X' "'$c"; fi
      out+=$c
    done
    dir=$out
  fi
  builtin printf '\e]7;file://%s\a' "$dir"
  # Con algo delante, como «(venv) », el prompt no empieza aquí: el motor lo deduce de la marca B.
  if [[ $PS1 == "$_ant_a"* ]]; then builtin printf '\e]133;A;k=%s%s\a' "$_ant_key" "$late"; fi
  builtin printf '\002'
  # Salir del subshell, y no volver con un código de error, no activa una trampa ERR.
  builtin exit "$s"
}

# El comando terminó con el código $1, o el prompt acabó sin ejecutar nada. Quien la llama pone en `late` el
# campo `l=1` si PROMPT_COMMAND pudo escribir algo antes.
_ant_end() {
  if [[ $_ant_ran == 1 ]]; then
    builtin printf '\e]133;D;k=%s%s;e=%s\a' "$_ant_key" "$late" "$1"
  elif [[ $_ant_shown == 1 ]]; then
    builtin printf '\e]133;D;k=%s%s\a' "$_ant_key" "$late"
  fi
}

# Último de PROMPT_COMMAND: algunos temas rehacen el prompt cada vez.
_ant_prompt() {
  local -
  builtin set +xeauE
  _ant_wrap
  _ant_order
  # Al instalarse, bash-preexec se activa antes de llegar aquí, y su aviso de DEBUG se desactiva con esta función.
  if [[ ${PROMPT_COMMAND[*]:(-1)} == __bp_interactive_mode ]]; then __bp_interactive_mode; fi
  return 0
}

_ant_wrap() {
  PS1=${PS1//"$_ant_a"/}
  PS1=${PS1//"$_ant_b"/}
  PS0=${PS0//"$_ant_c"/}
  if shopt -q promptvars; then PS1=$_ant_a$PS1$_ant_b PS0=$_ant_c$PS0; fi
}

# Deja lo nuestro al final de PROMPT_COMMAND, también si alguien lo cambió. bash ejecuta una copia.
_ant_order() {
  local nl=$'\n' attrs=("${PROMPT_COMMAND[@]@a}") user=() i text all= own= after= bp=
  for i in "${!PROMPT_COMMAND[@]}"; do
    text=${PROMPT_COMMAND[i]}
    if [[ $text == "$_ant_final" ]]; then
      own=1
      continue
    fi
    if [[ $text == __bp_interactive_mode ]]; then
      bp=$text
      continue
    fi
    # Alguien pudo unir las líneas con `;`.
    text=${text//"${_ant_final//"$nl"/;}"/"$_ant_final"}
    text=${text//";$_ant_final"/}
    text=${text//"$nl$_ant_final"/}
    if [[ $text == *"$_ant_final"* ]]; then
      text=${text//"$_ant_final"/}
      # Sin lo nuestro delante, lo que separaba sobra.
      while [[ $text == [[:space:]\;]* ]]; do text=${text:1}; done
    fi
    if [[ $own ]]; then after=1; fi
    user+=("$text")
    if [[ $text ]]; then all+=${all:+;}$text; fi
  done

  # Sin nada del usuario tampoco queda nada nuestro: muchos archivos miran si está vacío.
  if [[ ! $all$bp && ! $own && ${PROMPT_COMMAND[*]-} != *"$_ant_final"* ]]; then return; fi
  if [[ $_ant_lost == 2 && $own && ! $after$bp ]]; then
    # La lista la hizo PS0: sin ella, el usuario tendría un texto.
    if ((${#user[@]})); then user=("$all"); fi
    attrs=("${attrs[*]//a/}")
  fi
  _ant_lost=0
  i=$((${#user[@]} - 1))
  if [[ $all$bp ]] && ((i >= 0)); then
    # Con `;`, quien busca «;algo;» también lo encuentra. No vale si el texto acaba de otra forma.
    case ${user[i]} in
      '') ;;
      *[[:space:]\;\&\\] | *'#'* | *'<<'* | *';;'*) user[i]+=$nl ;;
      *) user[i]+=';' ;;
    esac
    user[i]+=$_ant_final
  fi
  if [[ ${attrs[*]-} == *a* ]]; then
    PROMPT_COMMAND=("${user[@]}" ${bp:+"$bp"})
  else
    unset -v PROMPT_COMMAND
    if ((i >= 0)); then PROMPT_COMMAND=${user[0]}; fi
    if [[ ${attrs[*]-} == *x* ]]; then export PROMPT_COMMAND; fi
  fi
}

# Escribe algo si se pueden ejecutar órdenes sin que las vea nadie. $2: la trampa DEBUG; la de bash-preexec sabe
# ignorarlas. Acaba el subshell con $1, que es el $? que ve la primera orden del bucle.
_ant_free() {
  if [[ ! $2 || $2 == *__bp_* ]]; then builtin printf .; fi
  builtin exit "$1"
}

# Si cambiaron a la vez el prompt y PROMPT_COMMAND, ya no queda nadie para volver a marcarlo. Lo añade PS0, que puede
# asignar un elemento vacío sin ejecutar órdenes. Escribe 2 si el usuario tenía un texto o nada, y 1 si tenía una lista.
# No si está exportado, porque bash no exporta listas, ni antes de 5.1, que no las admite aquí.
_ant_find() {
  local s=$1 attrs
  builtin set +xeauE
  if ((_ant_list)) && [[ $PS1 != *"$_ant_b"* && ${PROMPT_COMMAND[*]-} != *_ant_prompt* && $(_ant_free 0 "$2") ]]; then
    attrs=("${PROMPT_COMMAND[@]@a}")
    if [[ ${attrs[*]-} != *x* ]] && (PROMPT_COMMAND[1000]=); then
      if [[ ${attrs[*]-} == *a* ]]; then builtin printf 1; else builtin printf 2; fi
    fi
  fi
  builtin exit "$s"
}

# Marca de ejecución. La llama PS0 en un subshell, con $? y la trampa DEBUG.
_ant_command() {
  local s=$1 h ps2 late=
  builtin set +xeauE
  if [[ $PS1 != *"$_ant_b"* ]]; then
    # Este prompt salió sin marcas, y quizá falta el final del comando anterior.
    if [[ $_ant_ran == 1 ]]; then _ant_end "$s"; fi
    # Si _ant_prompt puede arreglar el siguiente, solo se queda sin tarjeta este comando.
    if [[ $(_ant_free 0 "$2") && ${PROMPT_COMMAND[*]-} == *_ant_prompt* ]]; then
      builtin printf '\e]133;L;k=%s\a' "$_ant_key"
      return
    fi
    # Una C sin B le dice al motor que use la vista clásica.
  fi
  builtin printf '\e]133;C;k=%s;v=1' "$_ant_key"
  _ant_fields
  builtin printf '\a'
}
# Lo último del historial puede no ser lo que se ejecutó (repetido, con espacio delante, guardado por partes): el motor
# lo compara con lo que se ve.
_ant_fields() {
  if [[ ! -o history ]]; then return; fi
  # Si es de solo lectura, no se puede separar la fecha del comando.
  local HISTTIMEFORMAT= || return
  # Con barra, porque dentro de $(…) sí valen los alias.
  h=$(\builtin history 1)
  # Delante van el número, un espacio (o un asterisco si se editó) y otro espacio.
  h=${h#"${h%%[0-9]*}"}
  h=${h#"${h%%[!0-9]*}"}
  h=${h:2}
  if [[ ! $h ]] || ((${#h} > 100000)); then return; fi
  if [[ ${HISTIGNORE-} ]]; then
    # Lo que bash salta puede verse igual que el anterior, salvo si este no tiene tabuladores y, sin `p`, ocupa una línea.
    if [[ $h == *$'\t'* ]]; then return; fi
  else
    # Lo mismo con lo que empieza por espacio.
    if [[ ${HISTCONTROL-} == *ignore[sb]* && $h == $'\t'*[!$' \t']*$'\t'* ]]; then return; fi
    ps2=${PS2@P}
    if [[ $ps2 != *[[:cntrl:]\;]* ]]; then builtin printf ';p=%s' "$ps2"; fi
  fi
  builtin printf ';cmd=%q' "$h"
}

# Marca el primer prompt, si nada lo impide.
_ant_start() {
  local -
  builtin set +xeauE
  # Con functrace, la trampa DEBUG vería también los subshells.
  if [[ -o functrace ]] || ! shopt -q promptvars || ! (PS0= && PS1= && PROMPT_COMMAND=) 2>/dev/null; then return 0; fi
  _ant_wrap
  _ant_order
}

_ant_i=
if ((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 404)) && [[ $_ant_key ]]; then
  _ant_ran=0 _ant_shown=0 _ant_zero=0 _ant_lost=0
  ((_ant_list = BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 501)) || :
  # Referencias y no marcas: si el prompt está exportado, otro shell no hereda la clave ni enseña nada.
  # Las expresiones ${_ant_zero#$((…))} apuntan el estado sin escribir nada.
  _ant_mark_b=$'\001\e]133;B;k='$_ant_key$'\a\002'
  _ant_a='${_ant_key:+$({ _ant_begin; } 2>/dev/null)${_ant_zero#$((_ant_ran=0*(_ant_shown=1)))}}'
  _ant_b='${_ant_mark_b-}'
  _ant_c='${_ant_key:+${_ant_zero#$((0*(_ant_lost=0$({ _ant_find "$?" "$(\builtin trap -p DEBUG)"; } 2>/dev/null))))}${_ant_add[_ant_lost]#"${_ant_add[_ant_lost]:+${PROMPT_COMMAND[1000]:=$_ant_final}}"}$({ _ant_command "$?" "$(\builtin trap -p DEBUG)"; } 2>/dev/null)${_ant_zero#$((0*(_ant_ran=1)))}}'
  # bash-preexec compara cada orden con las líneas de PROMPT_COMMAND: por eso `:` tiene la suya, y `do` va acompañado
  # para que el texto siga valiendo si alguien cambia los saltos por `;`.
  _ant_final='for _ant_i in ${_ant_key:+$(_ant_free "$?" "$(\builtin trap -p DEBUG)")}
do :
:
_ant_prompt
done 2>/dev/null'
  _ant_add=("" "$_ant_final" "$_ant_final")
else
  unset _ant_key
fi

if [ -r /etc/profile ]; then . /etc/profile; fi
if [ -r ~/.bash_profile ]; then
  . ~/.bash_profile
elif [ -r ~/.bash_login ]; then
  . ~/.bash_login
elif [ -r ~/.profile ]; then
  . ~/.profile
fi

# Con una trampa DEBUG ya puesta no hay forma de marcar el prompt sin que se vea: vista clásica.
{
  for _ant_i in ${_ant_key:+$(_ant_free "$?" "$(\builtin trap -p DEBUG)")}; do _ant_start; done
} 2>/dev/null
