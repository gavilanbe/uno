# 🎴 UNO para la terminal — atajos
#
# Uso rápido:
#   make            # compila y muestra esta ayuda
#   make play       # partida rápida: tú + 3 bots
#   make solo BOTS=2 NAME=Nahuel
#   make server SEATS=4
#   make join HOST=192.168.1.50 NAME=Ana
#   make install    # copia el binario a ~/.cargo/bin (queda como `uno`)
#   make test

# ---- Parámetros configurables (sobreescribibles en la línea de comandos) ----
BOTS  ?= 3
SEATS ?= 4
HOST  ?= 127.0.0.1
PORT  ?= 45777
NAME  ?= Tu

BIN := target/release/uno

.DEFAULT_GOAL := help

# ---- Compilación ----
.PHONY: build
build: ## Compila en modo release
	cargo build --release

$(BIN): build

# ---- Jugar ----
.PHONY: play
play: $(BIN) ## Partida rápida contra bots (atajo de `solo`)
	./$(BIN) solo --bots $(BOTS) --name "$(NAME)"

.PHONY: solo
solo: $(BIN) ## Jugar contra N bots:   make solo BOTS=2 NAME=Yo
	./$(BIN) solo --bots $(BOTS) --name "$(NAME)"

.PHONY: server
server: $(BIN) ## Alojar una mesa en red:   make server SEATS=4 PORT=45777
	./$(BIN) server --seats $(SEATS) --port $(PORT)

.PHONY: join
join: $(BIN) ## Unirse a una mesa:   make join HOST=192.168.1.50 NAME=Ana
	./$(BIN) join $(HOST) --port $(PORT) --name "$(NAME)"

# ---- Calidad ----
.PHONY: test
test: ## Ejecuta los tests
	cargo test

.PHONY: check
check: ## Comprobación rápida sin generar binario
	cargo check

.PHONY: clean
clean: ## Borra los artefactos de compilación
	cargo clean

# ---- Instalación en el PATH ----
.PHONY: install
install: ## Instala `uno` en ~/.cargo/bin (luego juega con: uno solo)
	cargo install --path . --force
	@echo ""
	@echo "✅ Instalado. Ahora puedes jugar desde cualquier sitio con:  uno solo"

.PHONY: uninstall
uninstall: ## Desinstala el binario `uno`
	cargo uninstall uno

# ---- Ayuda autogenerada ----
.PHONY: help
help: ## Muestra esta ayuda
	@echo "🎴 UNO para la terminal"
	@echo ""
	@echo "Objetivos disponibles:"
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' $(MAKEFILE_LIST) \
		| sort \
		| awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[1m%-10s\033[0m %s\n", $$1, $$2}'
	@echo ""
	@echo "Variables: BOTS=$(BOTS) SEATS=$(SEATS) HOST=$(HOST) PORT=$(PORT) NAME=$(NAME)"
	@echo "Ejemplos:"
	@echo "  make play"
	@echo "  make solo BOTS=2 NAME=Nahuel"
	@echo "  make server SEATS=4"
	@echo "  make join HOST=192.168.1.50 NAME=Ana"
