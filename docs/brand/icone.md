# Le icone di Ultimate PC Manager

Una buona icona si riconosce dalla sagoma. Il verde mette in risalto il pezzo che ne spiega la funzione. In **Performance** la base a U sostiene un grafico e il verde segna la cima della barra più alta. In **Startup Apps** la stessa base sostiene una freccia che esce verso destra.

| App | Performance | Startup Apps | Summary |
|:---:|:---:|:---:|:---:|
| <img src="../../assets/brand/icon-small.png" width="64" alt="Marchio con modulo al centro della U"> | ![Grafico nella U](../../assets/icons/dark/performance.png) | ![Freccia in uscita](../../assets/icons/dark/startup-apps.png) | ![Quattro moduli nella U](../../assets/icons/dark/summary.png) |

La U e il modulo centrale vengono dal [marchio](brief.md). Nell’interfaccia diventano pezzi da ricombinare. La cornice quadrata del marchio resta sull’icona dell’app. Le icone interne hanno lo sfondo trasparente.

## Scegliere la famiglia

Il [registro dell’app](../../src/widgets/icons.rs) contiene **19 icone di pagina** e **36 glifi**, ciascuno in due varianti. Le dimensioni qui sotto sono in punti logici dell’interfaccia. Ogni file sorgente misura **96 × 96 pixel**.

| Uso | Dimensione | Esempi alla scala indicativa di 1 pixel per punto |
|---|---:|---|
| Pagine, titoli e navigazione | 18 pt | <img src="../../assets/icons/light/performance.png" width="18" alt="Performance"> Performance · <img src="../../assets/icons/light/settings.png" width="18" alt="Settings"> Settings |
| Glifi nei pulsanti e negli avvisi | 15 pt | <img src="../../assets/glyphs/light/admin-shield.png" width="15" alt="Privilegi di amministratore"> Amministratore · <img src="../../assets/glyphs/light/warning.png" width="15" alt="Avviso"> Avviso |
| Controlli numerici | 12 pt | <img src="../../assets/glyphs/light/minus.png" width="12" alt="Riduci"> 5 <img src="../../assets/glyphs/light/plus.png" width="12" alt="Aumenta"> |
| Ordinamento e menu | 11 pt | Nome <img src="../../assets/glyphs/light/sort-up.png" width="11" alt="Ordine crescente"> · Altre azioni <img src="../../assets/glyphs/light/chevron-down.png" width="11" alt="Apri menu"> |

## Costruire la forma

1. **Parti dal profilo esterno.** Usa masse piene, barre larghe e tagli diagonali a 45°. Riserva le curve agli oggetti che si riconoscono dal cerchio, come il quadrante, la lente o il mozzo della ventola.
2. **Separa i pezzi con il vuoto.** Lascia passare lo sfondo tra i moduli. Mantieni aperti i fori e gli incastri anche in miniatura. Se due pezzi si fondono, elimina prima il dettaglio meno utile.
3. **Scegli un solo punto focale.** Può essere un componente, un’azione o un dato. In una fila di elementi ripetuti basta evidenziarne uno. Mantieni le superfici piatte, senza ombre, riflessi o bordi decorativi.
4. **Bilancia il peso a vista.** Confronta il disegno con le icone adiacenti alla dimensione d’uso. Una freccia inclinata e un chip quadrato possono richiedere margini diversi per apparire della stessa grandezza.

| Tema scuro | Tema chiaro | Dettaglio da riprendere |
|:---:|:---:|---|
| ![Services scuro](../../assets/icons/dark/services.png) | ![Services chiaro](../../assets/icons/light/services.png) | **Services** · I blocchi grigi si incastrano attorno a un modulo verde. Gli angoli tagliati si ripetono su più pezzi. |
| ![System Info scuro](../../assets/icons/dark/system-info.png) | ![System Info chiaro](../../assets/icons/light/system-info.png) | **System Info** · I contatti esterni identificano il chip. La “i” verde al centro distingue le informazioni di sistema dal simbolo della CPU. |
| ![Ricerca scuro](../../assets/glyphs/dark/search.png) | ![Ricerca chiaro](../../assets/glyphs/light/search.png) | **Search** · Un anello e un manico staccato bastano per riconoscere la lente. La diagonale del manico guida lo sguardo. |
| ![Aggiorna scuro](../../assets/glyphs/dark/refresh.png) | ![Aggiorna chiaro](../../assets/glyphs/light/refresh.png) | **Refresh** · La punta verde indica il verso del movimento. L’apertura nell’anello rimane visibile a dimensioni ridotte. |
| ![Menu scuro](../../assets/glyphs/dark/chevron-down.png) | ![Menu chiaro](../../assets/glyphs/light/chevron-down.png) | **Chevron** · Due barre grigie indicano la direzione. Anche i segni di ordinamento, più e meno restano neutri. |
| ![Avviso scuro](../../assets/glyphs/dark/warning.png) | ![Avviso chiaro](../../assets/glyphs/light/warning.png) | **Warning** · Il punto esclamativo è ambra. Il triangolo conserva il significato anche senza colore. |

## Colori e stati

Questi sono i colori pieni più frequenti misurati nei PNG. I bordi antialias contengono tonalità intermedie. Il nome della cartella indica il **tema dello sfondo** su cui disegnare l’icona.

| Ruolo | [Scuro](../../assets/icons/dark/) | [Chiaro](../../assets/icons/light/) |
|---|---|---|
| Struttura | `#C8C8C8` | `#3D3D3D` |
| Pezzo in evidenza | `#52FF8C` | `#08713A` |
| Avviso, solo `warning` | `#F0B42C` | `#825400` |

Il verde appartiene al disegno anche quando la pagina è inattiva. Per indicare la selezione usa lo stato della riga. Mantieni la stessa geometria nei due temi.

Le icone di pagina conservano i colori del file. Per i glifi, i [controlli](../../src/widgets/parts.rs) scelgono lo stato al momento del disegno.

| Contesto | Resa |
|---|---|
| Superficie normale | `Ink::Theme` usa il PNG del tema corrente con i suoi colori. |
| Azione disabilitata su superficie normale | `Ink::Faded` attenua il glifo con un fattore di 0,5. |
| Pulsante a fondo pieno | `Ink::On(colour)` usa la variante della cartella `dark` in entrambi i temi e la moltiplica per il colore del testo del pulsante. |

## Verificare una nuova icona

- [ ] Confrontala con le [pagine](../../assets/icons/) o i [glifi](../../assets/glyphs/) esistenti. Riutilizza lo stesso simbolo quando l’azione è identica.
- [ ] Esporta due PNG trasparenti da 96 × 96 px con lo stesso nome in minuscolo e parole separate da trattini, per esempio `memory-stick.png` nelle cartelle `dark` e `light`.
- [ ] Affianca le varianti sui rispettivi sfondi reali. Controlla centratura, spazi vuoti e leggibilità alla dimensione del controllo. Prova anche lo stato disabilitato e il fondo pieno dove previsti.
- [ ] Verifica che il significato resti chiaro in scala di grigi. Assegna un nome accessibile ai comandi che mostrano solo il simbolo.
- [ ] Registra il nome in `ICONS` o `GLYPHS` in [icons.rs](../../src/widgets/icons.rs). Per una pagina usa il suo ID. Se aggiungi un glifo, aggiorna anche il conteggio nel test `every_glyph_has_a_square_png_in_both_themes`.
