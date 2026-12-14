'use strict';
// PhoneBox interface and catalog translations for the AI usage widget and template.
// Loads after locale-zz-night.js and uses its deep merge (check-release.py parses the literal below).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": {
    "strings": {
      "w.aiUsage.title": "AI usage",
      "w.aiUsage.today": "Today",
      "w.aiUsage.7d": "7d",
      "w.aiUsage.30d": "30d",
      "w.aiUsage.all": "All",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "External",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Tokens",
      "w.aiUsage.cacheHit": "Cache hit",
      "w.aiUsage.streak": "{n}d streak",
      "w.aiUsage.nothing": "No AI usage recorded yet",
      "w.aiUsage.notHere": "Update PhoneBox on the computer to view AI usage"
    },
    "catalog": {
      "AI usage": "AI usage",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.",
      "Default time range": "Default time range",
      "Today": "Today",
      "Last 7 days": "Last 7 days",
      "Last 30 days": "Last 30 days",
      "Default source filter": "Default source filter",
      "All sources": "All sources",
      "Cindy only": "Cindy only",
      "External only": "External only",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "All-computer AI token usage, live burn rate, heatmap and breakdown."
    }
  },
  "tr": {
    "strings": {
      "w.aiUsage.title": "Yapay zeka kullanımı",
      "w.aiUsage.today": "Bugün",
      "w.aiUsage.7d": "7g",
      "w.aiUsage.30d": "30g",
      "w.aiUsage.all": "Tümü",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Harici",
      "w.aiUsage.burnRate": "{rate}/dk",
      "w.aiUsage.tokens": "Jeton",
      "w.aiUsage.cacheHit": "Önbellek isabeti",
      "w.aiUsage.streak": "{n}g seri",
      "w.aiUsage.nothing": "Henüz yapay zeka kullanımı kaydedilmedi",
      "w.aiUsage.notHere": "Yapay zeka kullanımını görmek için bilgisayardaki PhoneBox'ı güncelleyin"
    },
    "catalog": {
      "AI usage": "Yapay zeka kullanımı",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Cindy ve bağımsız CLI/IDE araçları genelinde bilgisayar çapında yapay zeka jeton kullanımı; canlı tüketim hızı, etkinlik ısı haritası ve araç/model dökümüyle.",
      "Default time range": "Varsayılan zaman aralığı",
      "Today": "Bugün",
      "Last 7 days": "Son 7 gün",
      "Last 30 days": "Son 30 gün",
      "Default source filter": "Varsayılan kaynak filtresi",
      "All sources": "Tüm kaynaklar",
      "Cindy only": "Yalnızca Cindy",
      "External only": "Yalnızca harici",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Bilgisayar genelinde yapay zeka jeton kullanımı, canlı hız, ısı haritası ve döküm."
    }
  },
  "de": {
    "strings": {
      "w.aiUsage.title": "KI-Nutzung",
      "w.aiUsage.today": "Heute",
      "w.aiUsage.7d": "7 T.",
      "w.aiUsage.30d": "30 T.",
      "w.aiUsage.all": "Alle",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Extern",
      "w.aiUsage.burnRate": "{rate}/Min.",
      "w.aiUsage.tokens": "Token",
      "w.aiUsage.cacheHit": "Cache-Treffer",
      "w.aiUsage.streak": "{n} T. Serie",
      "w.aiUsage.nothing": "Noch keine KI-Nutzung aufgezeichnet",
      "w.aiUsage.notHere": "Aktualisiere PhoneBox auf dem Computer, um die KI-Nutzung zu sehen"
    },
    "catalog": {
      "AI usage": "KI-Nutzung",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Computerweite KI-Token-Nutzung über Cindy und eigenständige CLI/IDE-Tools hinweg, mit Live-Verbrauchsrate, Aktivitäts-Heatmap und Tool-/Modellaufschlüsselung.",
      "Default time range": "Standard-Zeitraum",
      "Today": "Heute",
      "Last 7 days": "Letzte 7 Tage",
      "Last 30 days": "Letzte 30 Tage",
      "Default source filter": "Standard-Quellenfilter",
      "All sources": "Alle Quellen",
      "Cindy only": "Nur Cindy",
      "External only": "Nur extern",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Computerweite KI-Token-Nutzung, Live-Verbrauchsrate, Heatmap und Aufschlüsselung."
    }
  },
  "fr": {
    "strings": {
      "w.aiUsage.title": "Usage IA",
      "w.aiUsage.today": "Aujourd'hui",
      "w.aiUsage.7d": "7 j",
      "w.aiUsage.30d": "30 j",
      "w.aiUsage.all": "Tout",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Externe",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Jetons",
      "w.aiUsage.cacheHit": "Succès du cache",
      "w.aiUsage.streak": "Série {n} j",
      "w.aiUsage.nothing": "Aucune utilisation IA enregistrée",
      "w.aiUsage.notHere": "Mettez à jour PhoneBox sur l'ordinateur pour voir l'usage IA"
    },
    "catalog": {
      "AI usage": "Usage IA",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Consommation globale de jetons IA sur Cindy et les outils CLI/IDE autonomes, avec rythme en direct, carte thermique d'activité et répartition par outil/modèle.",
      "Default time range": "Plage horaire par défaut",
      "Today": "Aujourd'hui",
      "Last 7 days": "7 derniers jours",
      "Last 30 days": "30 derniers jours",
      "Default source filter": "Filtre de source par défaut",
      "All sources": "Toutes les sources",
      "Cindy only": "Cindy uniquement",
      "External only": "Externe uniquement",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Consommation globale de jetons IA, rythme en direct, carte thermique et répartition."
    }
  },
  "es": {
    "strings": {
      "w.aiUsage.title": "Uso de IA",
      "w.aiUsage.today": "Hoy",
      "w.aiUsage.7d": "7 d",
      "w.aiUsage.30d": "30 d",
      "w.aiUsage.all": "Todo",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Externo",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Tokens",
      "w.aiUsage.cacheHit": "Aciertos caché",
      "w.aiUsage.streak": "Racha {n} d",
      "w.aiUsage.nothing": "Aún no hay uso de IA registrado",
      "w.aiUsage.notHere": "Actualiza PhoneBox en el equipo para ver el uso de IA"
    },
    "catalog": {
      "AI usage": "Uso de IA",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Consumo total de tokens de IA en todo el equipo entre Cindy y herramientas CLI/IDE independientes, con ritmo en vivo, mapa de calor y desglose por herramienta/modelo.",
      "Default time range": "Rango de tiempo predeterminado",
      "Today": "Hoy",
      "Last 7 days": "Últimos 7 días",
      "Last 30 days": "Últimos 30 días",
      "Default source filter": "Filtro de origen predeterminado",
      "All sources": "Todos los orígenes",
      "Cindy only": "Solo Cindy",
      "External only": "Solo externo",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Consumo global de tokens de IA, ritmo en vivo, mapa de calor y desglose."
    }
  },
  "it": {
    "strings": {
      "w.aiUsage.title": "Uso IA",
      "w.aiUsage.today": "Oggi",
      "w.aiUsage.7d": "7g",
      "w.aiUsage.30d": "30g",
      "w.aiUsage.all": "Tutto",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Esterno",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Token",
      "w.aiUsage.cacheHit": "Cache hit",
      "w.aiUsage.streak": "Serie {n}g",
      "w.aiUsage.nothing": "Nessun utilizzo IA registrato",
      "w.aiUsage.notHere": "Aggiorna PhoneBox sul computer per vedere l'uso IA"
    },
    "catalog": {
      "AI usage": "Uso IA",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Consumo complessivo di token IA sul computer tra Cindy e strumenti CLI/IDE autonomi, con ritmo in tempo reale, mappa di calore e dettaglio per strumento/modello.",
      "Default time range": "Intervallo di tempo predefinito",
      "Today": "Oggi",
      "Last 7 days": "Ultimi 7 giorni",
      "Last 30 days": "Ultimi 30 giorni",
      "Default source filter": "Filtro origine predefinito",
      "All sources": "Tutte le origini",
      "Cindy only": "Solo Cindy",
      "External only": "Solo esterno",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Consumo complessivo di token IA, ritmo in tempo reale, mappa di calore e dettaglio."
    }
  },
  "pt": {
    "strings": {
      "w.aiUsage.title": "Uso de IA",
      "w.aiUsage.today": "Hoje",
      "w.aiUsage.7d": "7d",
      "w.aiUsage.30d": "30d",
      "w.aiUsage.all": "Tudo",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Externo",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Tokens",
      "w.aiUsage.cacheHit": "Acertos cache",
      "w.aiUsage.streak": "Série {n}d",
      "w.aiUsage.nothing": "Ainda sem uso de IA registado",
      "w.aiUsage.notHere": "Atualize o PhoneBox no computador para ver o uso de IA"
    },
    "catalog": {
      "AI usage": "Uso de IA",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Consumo total de tokens de IA no computador entre Cindy e ferramentas CLI/IDE autónomas, com ritmo em direto, mapa de calor e detalhe por ferramenta/modelo.",
      "Default time range": "Intervalo de tempo predefinido",
      "Today": "Hoje",
      "Last 7 days": "Últimos 7 dias",
      "Last 30 days": "Últimos 30 dias",
      "Default source filter": "Filtro de origem predefinido",
      "All sources": "Todas as origens",
      "Cindy only": "Apenas Cindy",
      "External only": "Apenas externo",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Consumo global de tokens de IA, ritmo em direto, mapa de calor e detalhe."
    }
  },
  "pt-BR": {
    "strings": {
      "w.aiUsage.title": "Uso de IA",
      "w.aiUsage.today": "Hoje",
      "w.aiUsage.7d": "7d",
      "w.aiUsage.30d": "30d",
      "w.aiUsage.all": "Tudo",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Externo",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Tokens",
      "w.aiUsage.cacheHit": "Acerto de cache",
      "w.aiUsage.streak": "Sequência {n}d",
      "w.aiUsage.nothing": "Nenhum uso de IA registrado ainda",
      "w.aiUsage.notHere": "Atualize o PhoneBox no computador para ver o uso de IA"
    },
    "catalog": {
      "AI usage": "Uso de IA",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Consumo total de tokens de IA no computador entre Cindy e ferramentas CLI/IDE avulsas, com taxa ao vivo, mapa de calor de atividade e detalhamento por ferramenta/modelo.",
      "Default time range": "Intervalo padrão",
      "Today": "Hoje",
      "Last 7 days": "Últimos 7 dias",
      "Last 30 days": "Últimos 30 dias",
      "Default source filter": "Filtro de origem padrão",
      "All sources": "Todas as origens",
      "Cindy only": "Somente Cindy",
      "External only": "Somente externo",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Consumo total de tokens de IA, taxa ao vivo, mapa de calor e detalhamento."
    }
  },
  "ro": {
    "strings": {
      "w.aiUsage.title": "Utilizare IA",
      "w.aiUsage.today": "Astăzi",
      "w.aiUsage.7d": "7z",
      "w.aiUsage.30d": "30z",
      "w.aiUsage.all": "Toate",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Extern",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Jetoane",
      "w.aiUsage.cacheHit": "Rată cache",
      "w.aiUsage.streak": "Serie {n}z",
      "w.aiUsage.nothing": "Nicio utilizare IA înregistrată încă",
      "w.aiUsage.notHere": "Actualizați PhoneBox pe computer pentru a vedea utilizarea IA"
    },
    "catalog": {
      "AI usage": "Utilizare IA",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Consumul de jetoane IA de pe tot computerul în Cindy și instrumente CLI/IDE independente, cu ritm în direct, hartă termică și defalcare pe instrument/model.",
      "Default time range": "Interval de timp implicit",
      "Today": "Astăzi",
      "Last 7 days": "Ultimele 7 zile",
      "Last 30 days": "Ultimele 30 de zile",
      "Default source filter": "Filtru de sursă implicit",
      "All sources": "Toate sursele",
      "Cindy only": "Doar Cindy",
      "External only": "Doar extern",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Consumul de jetoane IA pe tot computerul, ritm în direct, hartă termică și defalcare."
    }
  },
  "nl": {
    "strings": {
      "w.aiUsage.title": "AI-gebruik",
      "w.aiUsage.today": "Vandaag",
      "w.aiUsage.7d": "7d",
      "w.aiUsage.30d": "30d",
      "w.aiUsage.all": "Alles",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Extern",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Tokens",
      "w.aiUsage.cacheHit": "Cache-treffer",
      "w.aiUsage.streak": "{n}d reeks",
      "w.aiUsage.nothing": "Nog geen AI-gebruik vastgelegd",
      "w.aiUsage.notHere": "Werk PhoneBox op de computer bij om AI-gebruik te bekijken"
    },
    "catalog": {
      "AI usage": "AI-gebruik",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "AI-tokengebruik op de hele computer over Cindy en losse CLI/IDE-tools, met live verbruikssnelheid, activiteiten-heatmap en overzicht per tool/model.",
      "Default time range": "Standaard tijdsbereik",
      "Today": "Vandaag",
      "Last 7 days": "Laatste 7 dagen",
      "Last 30 days": "Laatste 30 dagen",
      "Default source filter": "Standaard bronfilter",
      "All sources": "Alle bronnen",
      "Cindy only": "Alleen Cindy",
      "External only": "Alleen extern",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "AI-tokengebruik op de hele computer, live snelheid, heatmap en overzicht."
    }
  },
  "pl": {
    "strings": {
      "w.aiUsage.title": "Użycie AI",
      "w.aiUsage.today": "Dziś",
      "w.aiUsage.7d": "7d",
      "w.aiUsage.30d": "30d",
      "w.aiUsage.all": "Wszystko",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Zewnętrzne",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Tokeny",
      "w.aiUsage.cacheHit": "Trafienia cache",
      "w.aiUsage.streak": "Seria {n}d",
      "w.aiUsage.nothing": "Nie zapisano jeszcze użycia AI",
      "w.aiUsage.notHere": "Zaktualizuj PhoneBox na komputerze, aby zobaczyć użycie AI"
    },
    "catalog": {
      "AI usage": "Użycie AI",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Zużycie tokenów AI na całym komputerze w Cindy i osobnych narzędziach CLI/IDE, z tempem na żywo, mapą aktywności i podziałem na narzędzia i modele.",
      "Default time range": "Domyślny zakres czasu",
      "Today": "Dzisiaj",
      "Last 7 days": "Ostatnie 7 dni",
      "Last 30 days": "Ostatnie 30 dni",
      "Default source filter": "Domyślny filtr źródeł",
      "All sources": "Wszystkie źródła",
      "Cindy only": "Tylko Cindy",
      "External only": "Tylko zewnętrzne",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Zużycie tokenów AI na całym komputerze, tempo na żywo, mapa aktywności i podział."
    }
  },
  "ru": {
    "strings": {
      "w.aiUsage.title": "Расход ИИ",
      "w.aiUsage.today": "Сегодня",
      "w.aiUsage.7d": "7 дн.",
      "w.aiUsage.30d": "30 дн.",
      "w.aiUsage.all": "Все",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Внешние",
      "w.aiUsage.burnRate": "{rate}/мин",
      "w.aiUsage.tokens": "Токены",
      "w.aiUsage.cacheHit": "Попадание в кэш",
      "w.aiUsage.streak": "Серия {n} дн.",
      "w.aiUsage.nothing": "Использование ИИ пока не записано",
      "w.aiUsage.notHere": "Обновите PhoneBox на компьютере, чтобы видеть расход ИИ"
    },
    "catalog": {
      "AI usage": "Расход ИИ",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Общий расход токенов ИИ на компьютере в Cindy и отдельных инструментах CLI/IDE: текущая скорость, тепловая карта активности и разбивка по инструментам и моделям.",
      "Default time range": "Период по умолчанию",
      "Today": "Сегодня",
      "Last 7 days": "Последние 7 дней",
      "Last 30 days": "Последние 30 дней",
      "Default source filter": "Фильтр источников по умолчанию",
      "All sources": "Все источники",
      "Cindy only": "Только Cindy",
      "External only": "Только внешние",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Общий расход токенов ИИ, текущая скорость, тепловая карта и разбивка."
    }
  },
  "el": {
    "strings": {
      "w.aiUsage.title": "Χρήση AI",
      "w.aiUsage.today": "Σήμερα",
      "w.aiUsage.7d": "7η",
      "w.aiUsage.30d": "30η",
      "w.aiUsage.all": "Όλα",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Εξωτερικά",
      "w.aiUsage.burnRate": "{rate}/λεπτό",
      "w.aiUsage.tokens": "Διακριτικά",
      "w.aiUsage.cacheHit": "Επιτυχία cache",
      "w.aiUsage.streak": "Σερί {n}η",
      "w.aiUsage.nothing": "Δεν έχει καταγραφεί ακόμη χρήση AI",
      "w.aiUsage.notHere": "Ενημερώστε το PhoneBox στον υπολογιστή για προβολή της χρήσης AI"
    },
    "catalog": {
      "AI usage": "Χρήση AI",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Συνολική κατανάλωση διακριτικών AI σε όλο τον υπολογιστή από το Cindy και αυτόνομα εργαλεία CLI/IDE, με ζωντανό ρυθμό, χάρτη δραστηριότητας και ανάλυση ανά εργαλείο/μοντέλο.",
      "Default time range": "Προεπιλεγμένο χρονικό εύρος",
      "Today": "Σήμερα",
      "Last 7 days": "Τελευταίες 7 ημέρες",
      "Last 30 days": "Τελευταίες 30 ημέρες",
      "Default source filter": "Προεπιλεγμένο φίλτρο πηγής",
      "All sources": "Όλες οι πηγές",
      "Cindy only": "Μόνο Cindy",
      "External only": "Μόνο εξωτερικά",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Συνολική χρήση διακριτικών AI, ζωντανός ρυθμός, χάρτης θερμότητας και ανάλυση."
    }
  },
  "vi": {
    "strings": {
      "w.aiUsage.title": "Mức dùng AI",
      "w.aiUsage.today": "Hôm nay",
      "w.aiUsage.7d": "7 ngày",
      "w.aiUsage.30d": "30 ngày",
      "w.aiUsage.all": "Tất cả",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Bên ngoài",
      "w.aiUsage.burnRate": "{rate}/phút",
      "w.aiUsage.tokens": "Mã thông báo",
      "w.aiUsage.cacheHit": "Trúng bộ đệm",
      "w.aiUsage.streak": "Chuỗi {n} ngày",
      "w.aiUsage.nothing": "Chưa ghi nhận mức dùng AI nào",
      "w.aiUsage.notHere": "Cập nhật PhoneBox trên máy tính để xem mức dùng AI"
    },
    "catalog": {
      "AI usage": "Mức dùng AI",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Thống kê mức dùng token AI toàn máy tính trên Cindy và các công cụ CLI/IDE độc lập, kèm tốc độ tiêu thụ trực tiếp, bản đồ nhiệt hoạt động và phân tách theo công cụ/mô hình.",
      "Default time range": "Khoảng thời gian mặc định",
      "Today": "Hôm nay",
      "Last 7 days": "7 ngày qua",
      "Last 30 days": "30 ngày qua",
      "Default source filter": "Bộ lọc nguồn mặc định",
      "All sources": "Tất cả nguồn",
      "Cindy only": "Chỉ Cindy",
      "External only": "Chỉ bên ngoài",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Mức dùng token AI toàn máy tính, tốc độ trực tiếp, bản đồ nhiệt và phân tách chi tiết."
    }
  },
  "zh": {
    "strings": {
      "w.aiUsage.title": "AI 用量",
      "w.aiUsage.today": "今天",
      "w.aiUsage.7d": "7 天",
      "w.aiUsage.30d": "30 天",
      "w.aiUsage.all": "全部",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "外部",
      "w.aiUsage.burnRate": "{rate}/分",
      "w.aiUsage.tokens": "Token 总量",
      "w.aiUsage.cacheHit": "缓存命中",
      "w.aiUsage.streak": "连续 {n} 天",
      "w.aiUsage.nothing": "暂未记录到 AI 用量",
      "w.aiUsage.notHere": "请在电脑端更新 PhoneBox 以查看 AI 用量"
    },
    "catalog": {
      "AI usage": "AI 用量",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "汇总整台电脑上 Cindy 与独立 CLI/IDE 工具的 AI Token 消耗，提供实时燃速、活跃热力图及工具/模型明细。",
      "Default time range": "默认时间范围",
      "Today": "今天",
      "Last 7 days": "最近 7 天",
      "Last 30 days": "最近 30 天",
      "Default source filter": "默认来源筛选",
      "All sources": "全部来源",
      "Cindy only": "仅 Cindy",
      "External only": "仅外部工具",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "全机 AI Token 用量、实时燃速、热力图与分类明细。"
    }
  },
  "ja": {
    "strings": {
      "w.aiUsage.title": "AI 使用量",
      "w.aiUsage.today": "今日",
      "w.aiUsage.7d": "7日",
      "w.aiUsage.30d": "30日",
      "w.aiUsage.all": "すべて",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "外部",
      "w.aiUsage.burnRate": "{rate}/分",
      "w.aiUsage.tokens": "トークン",
      "w.aiUsage.cacheHit": "キャッシュ率",
      "w.aiUsage.streak": "{n}日連続",
      "w.aiUsage.nothing": "AI の使用履歴はまだありません",
      "w.aiUsage.notHere": "AI 使用量を表示するには PC 側の PhoneBox を更新してください"
    },
    "catalog": {
      "AI usage": "AI 使用量",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "PC 全体の Cindy と独立した CLI/IDE ツールにおける AI トークン消費量を、リアルタイム消費速度・アクティビティヒートマップ・ツール/モデル別内訳で表示します。",
      "Default time range": "デフォルトの期間",
      "Today": "今日",
      "Last 7 days": "過去 7 日間",
      "Last 30 days": "過去 30 日間",
      "Default source filter": "デフォルトのソース絞り込み",
      "All sources": "すべてのソース",
      "Cindy only": "Cindy のみ",
      "External only": "外部のみ",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "PC 全体の AI トークン使用量、リアルタイム消費速度、ヒートマップと内訳。"
    }
  },
  "ko": {
    "strings": {
      "w.aiUsage.title": "AI 사용량",
      "w.aiUsage.today": "오늘",
      "w.aiUsage.7d": "7일",
      "w.aiUsage.30d": "30일",
      "w.aiUsage.all": "전체",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "외부",
      "w.aiUsage.burnRate": "{rate}/분",
      "w.aiUsage.tokens": "토큰",
      "w.aiUsage.cacheHit": "캐시 적중률",
      "w.aiUsage.streak": "{n}일 연속",
      "w.aiUsage.nothing": "기록된 AI 사용량이 아직 없습니다",
      "w.aiUsage.notHere": "AI 사용량을 보려면 컴퓨터의 PhoneBox 를 업데이트하세요"
    },
    "catalog": {
      "AI usage": "AI 사용량",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "컴퓨터 전체에서 Cindy 와 독립형 CLI/IDE 도구의 AI 토큰 사용량을 실시간 소모 속도, 활동 히트맵, 도구/모델별 내역과 함께 표시합니다.",
      "Default time range": "기본 기간",
      "Today": "오늘",
      "Last 7 days": "최근 7일",
      "Last 30 days": "최근 30일",
      "Default source filter": "기본 소스 필터",
      "All sources": "모든 소스",
      "Cindy only": "Cindy 만",
      "External only": "외부만",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "컴퓨터 전체 AI 토큰 사용량, 실시간 소모 속도, 히트맵 및 내역."
    }
  },
  "id": {
    "strings": {
      "w.aiUsage.title": "Pemakaian AI",
      "w.aiUsage.today": "Hari ini",
      "w.aiUsage.7d": "7h",
      "w.aiUsage.30d": "30h",
      "w.aiUsage.all": "Semua",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Eksternal",
      "w.aiUsage.burnRate": "{rate}/mnt",
      "w.aiUsage.tokens": "Token",
      "w.aiUsage.cacheHit": "Hit singgahan",
      "w.aiUsage.streak": "Beruntun {n}h",
      "w.aiUsage.nothing": "Belum ada pemakaian AI tercatat",
      "w.aiUsage.notHere": "Perbarui PhoneBox di komputer untuk melihat pemakaian AI"
    },
    "catalog": {
      "AI usage": "Pemakaian AI",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Pemakaian token AI seluruh komputer di Cindy dan alat CLI/IDE mandiri, dengan laju konsumsi langsung, peta panas aktivitas, dan rincian alat/model.",
      "Default time range": "Rentang waktu bawaan",
      "Today": "Hari ini",
      "Last 7 days": "7 hari terakhir",
      "Last 30 days": "30 hari terakhir",
      "Default source filter": "Filter sumber bawaan",
      "All sources": "Semua sumber",
      "Cindy only": "Hanya Cindy",
      "External only": "Hanya eksternal",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Pemakaian token AI seluruh komputer, laju langsung, peta panas, dan rincian."
    }
  },
  "th": {
    "strings": {
      "w.aiUsage.title": "การใช้ AI",
      "w.aiUsage.today": "วันนี้",
      "w.aiUsage.7d": "7 วัน",
      "w.aiUsage.30d": "30 วัน",
      "w.aiUsage.all": "ทั้งหมด",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "ภายนอก",
      "w.aiUsage.burnRate": "{rate}/นาที",
      "w.aiUsage.tokens": "โทเค็น",
      "w.aiUsage.cacheHit": "อัตราแคช",
      "w.aiUsage.streak": "ต่อเนื่อง {n} วัน",
      "w.aiUsage.nothing": "ยังไม่มีบันทึกการใช้ AI",
      "w.aiUsage.notHere": "อัปเดต PhoneBox บนคอมพิวเตอร์เพื่อดูการใช้ AI"
    },
    "catalog": {
      "AI usage": "การใช้ AI",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "สรุปการใช้โทเค็น AI ทั้งคอมพิวเตอร์จาก Cindy และเครื่องมือ CLI/IDE แยกอิสระ พร้อมอัตราใช้แบบสด แผนที่ความร้อนกิจกรรม และรายละเอียดตามเครื่องมือ/โมเดล",
      "Default time range": "ช่วงเวลาเริ่มต้น",
      "Today": "วันนี้",
      "Last 7 days": "7 วันที่ผ่านมา",
      "Last 30 days": "30 วันที่ผ่านมา",
      "Default source filter": "ตัวกรองแหล่งข้อมูลเริ่มต้น",
      "All sources": "ทุกแหล่งข้อมูล",
      "Cindy only": "เฉพาะ Cindy",
      "External only": "เฉพาะภายนอก",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "การใช้โทเค็น AI ทั้งเครื่อง อัตราใช้สด แผนที่ความร้อน และรายละเอียด"
    }
  },
  "uk": {
    "strings": {
      "w.aiUsage.title": "Витрати ШІ",
      "w.aiUsage.today": "Сьогодні",
      "w.aiUsage.7d": "7 дн.",
      "w.aiUsage.30d": "30 дн.",
      "w.aiUsage.all": "Усі",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Зовнішні",
      "w.aiUsage.burnRate": "{rate}/хв",
      "w.aiUsage.tokens": "Токени",
      "w.aiUsage.cacheHit": "Влучання кешу",
      "w.aiUsage.streak": "Серія {n} дн.",
      "w.aiUsage.nothing": "Використання ШІ ще не записано",
      "w.aiUsage.notHere": "Оновіть PhoneBox на комп'ютері, щоб бачити витрати ШІ"
    },
    "catalog": {
      "AI usage": "Витрати ШІ",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Загальні витрати токенів ШІ на комп'ютері в Cindy та окремих інструментах CLI/IDE: поточна швидкість, теплова карта активності та розбивка за інструментами й моделями.",
      "Default time range": "Період за замовчуванням",
      "Today": "Сьогодні",
      "Last 7 days": "Останні 7 днів",
      "Last 30 days": "Останні 30 днів",
      "Default source filter": "Фільтр джерел за замовчуванням",
      "All sources": "Усі джерела",
      "Cindy only": "Лише Cindy",
      "External only": "Лише зовнішні",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Загальні витрати токенів ШІ, поточна швидкість, теплова карта й розбивка."
    }
  },
  "hi": {
    "strings": {
      "w.aiUsage.title": "AI उपयोग",
      "w.aiUsage.today": "आज",
      "w.aiUsage.7d": "7 दिन",
      "w.aiUsage.30d": "30 दिन",
      "w.aiUsage.all": "सभी",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "बाहरी",
      "w.aiUsage.burnRate": "{rate}/मिनट",
      "w.aiUsage.tokens": "टोकन",
      "w.aiUsage.cacheHit": "कैश हिट",
      "w.aiUsage.streak": "{n} दिन लगातार",
      "w.aiUsage.nothing": "अभी तक कोई AI उपयोग दर्ज नहीं हुआ",
      "w.aiUsage.notHere": "AI उपयोग देखने के लिए कंप्यूटर पर PhoneBox अपडेट करें"
    },
    "catalog": {
      "AI usage": "AI उपयोग",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Cindy और अलग CLI/IDE टूल में पूरे कंप्यूटर का AI टोकन उपयोग, लाइव खपत दर, गतिविधि हीटमैप और टूल/मॉडल विवरण के साथ।",
      "Default time range": "डिफ़ॉल्ट समय सीमा",
      "Today": "आज",
      "Last 7 days": "पिछले 7 दिन",
      "Last 30 days": "पिछले 30 दिन",
      "Default source filter": "डिफ़ॉल्ट स्रोत फ़िल्टर",
      "All sources": "सभी स्रोत",
      "Cindy only": "केवल Cindy",
      "External only": "केवल बाहरी",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "पूरे कंप्यूटर का AI टोकन उपयोग, लाइव खपत दर, हीटमैप और विवरण।"
    }
  },
  "cs": {
    "strings": {
      "w.aiUsage.title": "Spotřeba AI",
      "w.aiUsage.today": "Dnes",
      "w.aiUsage.7d": "7 d",
      "w.aiUsage.30d": "30 d",
      "w.aiUsage.all": "Vše",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "Externí",
      "w.aiUsage.burnRate": "{rate}/min",
      "w.aiUsage.tokens": "Tokeny",
      "w.aiUsage.cacheHit": "Úspěšnost cache",
      "w.aiUsage.streak": "Řada {n} d",
      "w.aiUsage.nothing": "Zatím není zaznamenána žádná spotřeba AI",
      "w.aiUsage.notHere": "Pro zobrazení spotřeby AI aktualizujte PhoneBox v počítači"
    },
    "catalog": {
      "AI usage": "Spotřeba AI",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "Celková spotřeba AI tokenů v počítači napříč Cindy a samostatnými nástroji CLI/IDE, včetně živé rychlosti, teplotní mapy aktivity a přehledu podle nástroje a modelu.",
      "Default time range": "Výchozí časové období",
      "Today": "Dnes",
      "Last 7 days": "Posledních 7 dní",
      "Last 30 days": "Posledních 30 dní",
      "Default source filter": "Výchozí filtr zdrojů",
      "All sources": "Všechny zdroje",
      "Cindy only": "Pouze Cindy",
      "External only": "Pouze externí",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "Celková spotřeba AI tokenů, živá rychlost, teplotní mapa a přehled."
    }
  },
  "ar": {
    "strings": {
      "w.aiUsage.title": "استخدام الذكاء الاصطناعي",
      "w.aiUsage.today": "اليوم",
      "w.aiUsage.7d": "7 أيام",
      "w.aiUsage.30d": "30 يوماً",
      "w.aiUsage.all": "الكل",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "خارجي",
      "w.aiUsage.burnRate": "{rate}/دقيقة",
      "w.aiUsage.tokens": "الرموز",
      "w.aiUsage.cacheHit": "إصابة التخزين المؤقت",
      "w.aiUsage.streak": "سلسلة {n} يوم",
      "w.aiUsage.nothing": "لم يُسجّل استخدام للذكاء الاصطناعي بعد",
      "w.aiUsage.notHere": "حدّث PhoneBox على الكمبيوتر لعرض استخدام الذكاء الاصطناعي"
    },
    "catalog": {
      "AI usage": "استخدام الذكاء الاصطناعي",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "إجمالي استهلاك رموز الذكاء الاصطناعي على الكمبيوتر عبر Cindy وأدوات CLI/IDE المستقلة، مع معدل استهلاك مباشر وخريطة نشاط حرارية وتفصيل حسب الأداة والنموذج.",
      "Default time range": "النطاق الزمني الافتراضي",
      "Today": "اليوم",
      "Last 7 days": "آخر 7 أيام",
      "Last 30 days": "آخر 30 يوماً",
      "Default source filter": "مرشح المصدر الافتراضي",
      "All sources": "جميع المصادر",
      "Cindy only": "Cindy فقط",
      "External only": "خارجي فقط",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "استهلاك رموز الذكاء الاصطناعي على الكمبيوتر، ومعدل الاستهلاك المباشر، والخريطة الحرارية، والتفصيل."
    }
  },
  "fa": {
    "strings": {
      "w.aiUsage.title": "مصرف هوش مصنوعی",
      "w.aiUsage.today": "امروز",
      "w.aiUsage.7d": "۷ روز",
      "w.aiUsage.30d": "۳۰ روز",
      "w.aiUsage.all": "همه",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "خارجی",
      "w.aiUsage.burnRate": "{rate}/دقیقه",
      "w.aiUsage.tokens": "توکن‌ها",
      "w.aiUsage.cacheHit": "نرخ کش",
      "w.aiUsage.streak": "پیاپی {n} روز",
      "w.aiUsage.nothing": "هنوز مصرف هوش مصنوعی ثبت نشده است",
      "w.aiUsage.notHere": "برای مشاهده مصرف هوش مصنوعی، PhoneBox را در رایانه به‌روزرسانی کنید"
    },
    "catalog": {
      "AI usage": "مصرف هوش مصنوعی",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "مصرف کل توکن‌های هوش مصنوعی در سراسر رایانه برای Cindy و ابزارهای مستقل CLI/IDE، همراه با نرخ مصرف زنده، نقشه حرارتی فعالیت و تفکیک ابزار/مدل.",
      "Default time range": "بازه زمانی پیش‌فرض",
      "Today": "امروز",
      "Last 7 days": "۷ روز گذشته",
      "Last 30 days": "۳۰ روز گذشته",
      "Default source filter": "فیلتر منبع پیش‌فرض",
      "All sources": "همه منابع",
      "Cindy only": "فقط Cindy",
      "External only": "فقط خارجی",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "مصرف کل توکن‌های هوش مصنوعی، نرخ زنده، نقشه حرارتی و تفکیک جزئیات."
    }
  },
  "zh-Hant": {
    "strings": {
      "w.aiUsage.title": "AI 用量",
      "w.aiUsage.today": "今天",
      "w.aiUsage.7d": "7 天",
      "w.aiUsage.30d": "30 天",
      "w.aiUsage.all": "全部",
      "w.aiUsage.cindy": "Cindy",
      "w.aiUsage.external": "外部",
      "w.aiUsage.burnRate": "{rate}/分",
      "w.aiUsage.tokens": "Token 總量",
      "w.aiUsage.cacheHit": "快取命中",
      "w.aiUsage.streak": "連續 {n} 天",
      "w.aiUsage.nothing": "尚未記錄到 AI 用量",
      "w.aiUsage.notHere": "請在電腦端更新 PhoneBox 以檢視 AI 用量"
    },
    "catalog": {
      "AI usage": "AI 用量",
      "All-computer AI token usage across Cindy and standalone CLI/IDE tools, with live burn rate, activity heatmap and tool/model breakdown.": "彙整整台電腦上 Cindy 與獨立 CLI/IDE 工具的 AI Token 消耗，提供即時燃速、活躍熱力圖及工具/模型明細。",
      "Default time range": "預設時間範圍",
      "Today": "今天",
      "Last 7 days": "最近 7 天",
      "Last 30 days": "最近 30 天",
      "Default source filter": "預設來源篩選",
      "All sources": "全部來源",
      "Cindy only": "僅 Cindy",
      "External only": "僅外部工具",
      "All-computer AI token usage, live burn rate, heatmap and breakdown.": "全機 AI Token 用量、即時燃速、熱力圖與分類明細。"
    }
  }
}));
